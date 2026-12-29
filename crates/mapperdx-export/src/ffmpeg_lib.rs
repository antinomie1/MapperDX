//! 基于 `ffmpeg-next` (`https://github.com/zmwangx/rust-ffmpeg`) 的动态链接 FFmpeg 封装。

use std::ffi::{CStr, CString};
use std::path::Path;
use std::ptr;

use ffmpeg_next as ff;
use ffmpeg_next::sys;

use crate::encoder::{
    DetectedEncoder, EncoderProbeResult, VideoCodec, collect_encoders_from,
    detect_vaapi_render_node,
};

fn ensure_init() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let _ = ff::init();
        ff::log::set_level(ff::log::Level::Error);
    });
}

fn av_err_string(prefix: &str, code: i32) -> String {
    let mut buf = [0i8; 128];
    let msg = unsafe {
        if sys::av_strerror(code, buf.as_mut_ptr(), buf.len()) == 0 {
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        } else {
            format!("code {code}")
        }
    };
    format!("{prefix}: {msg}")
}

/// 探测动态链接 `ffmpeg-next` 可用的硬件加速类型与视频编码器。
pub fn probe_linked_ffmpeg() -> EncoderProbeResult {
    ensure_init();
    let mut hwaccels = Vec::new();
    unsafe {
        let mut kind = sys::AVHWDeviceType::AV_HWDEVICE_TYPE_NONE;
        loop {
            kind = sys::av_hwdevice_iterate_types(kind);
            if kind == sys::AVHWDeviceType::AV_HWDEVICE_TYPE_NONE {
                break;
            }
            let name_ptr = sys::av_hwdevice_get_type_name(kind);
            if !name_ptr.is_null() {
                let s = CStr::from_ptr(name_ptr).to_string_lossy().into_owned();
                if !s.is_empty() {
                    hwaccels.push(s);
                }
            }
        }
    }

    let vaapi_render_node = detect_vaapi_render_node();
    let encoders = collect_encoders_from(vaapi_render_node.is_some(), |name| {
        ff::encoder::find_by_name(name).is_some_and(|c| c.medium() == ff::media::Type::Video)
    });

    EncoderProbeResult {
        ffmpeg_available: true,
        linked_available: true,
        binary_available: false,
        backend: "linked".to_owned(),
        hwaccels,
        encoders,
        vaapi_render_node,
    }
}

fn pick_audio_sample_fmt(codec: &ff::Codec) -> ff::format::Sample {
    let preferred = [
        ff::format::Sample::F32(ff::format::sample::Type::Planar),
        ff::format::Sample::F32(ff::format::sample::Type::Packed),
        ff::format::Sample::I16(ff::format::sample::Type::Planar),
        ff::format::Sample::I16(ff::format::sample::Type::Packed),
    ];
    if let Ok(audio) = codec.audio()
        && let Some(fmts) = audio.formats()
    {
        let available: Vec<_> = fmts.collect();
        for p in preferred {
            if available.contains(&p) {
                return p;
            }
        }
        if let Some(&first) = available.first() {
            return first;
        }
    }
    ff::format::Sample::F32(ff::format::sample::Type::Planar)
}

fn pick_audio_sample_rate(codec: &ff::Codec, preferred_sr: u32) -> u32 {
    if let Ok(audio) = codec.audio()
        && let Some(rates) = audio.rates()
    {
        let available: Vec<i32> = rates.collect();
        if available.is_empty() {
            return preferred_sr;
        }
        if available.contains(&(preferred_sr as i32)) {
            return preferred_sr;
        }
        for r in [48_000, 44_100] {
            if available.contains(&r) {
                return r as u32;
            }
        }
        return available[0] as u32;
    }
    preferred_sr
}

struct AudioEncodeState {
    enc: ff::encoder::Audio,
    stream_index: usize,
    swr: ff::software::resampling::Context,
    frame_size: usize,
    sample_rate: u32,
    sample_fmt: ff::format::Sample,
    in_sample_rate: u32,
    next_pts: i64,
    is_variable_frame_size: bool,
}

/// 基于 `ffmpeg-next` 的视频 + 音频交错编码器。
pub struct LinkedEncoder {
    octx: ff::format::context::Output,
    v_enc: ff::encoder::Video,
    v_stream_index: usize,
    v_sws: ff::software::scaling::Context,
    v_rgba_frame: ff::frame::Video,
    v_sw_frame: ff::frame::Video,
    v_hw_frame: Option<ff::frame::Video>,
    uses_vaapi: bool,
    width: u32,
    height: u32,
    next_v_pts: i64,
    audio: Option<AudioEncodeState>,
    pkt: ff::Packet,
}

unsafe impl Send for LinkedEncoder {}

impl LinkedEncoder {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        out_path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        enc: &DetectedEncoder,
        crf: u32,
        target_kbps: u32,
        maxrate_kbps: u32,
        use_explicit_bitrate: bool,
        vaapi_node: Option<&str>,
        has_audio: bool,
        audio_in_sr: u32,
    ) -> Result<Self, String> {
        ensure_init();

        let format_hint = match enc.codec {
            VideoCodec::Vp9 => Some("webm"),
            VideoCodec::Gif => Some("gif"),
            _ => None,
        };
        let mut octx = match format_hint {
            Some(fmt) => ff::format::output_as(out_path, fmt),
            None => ff::format::output(out_path),
        }
        .map_err(|e| format!("创建输出容器失败: {e}"))?;

        let global_header = octx
            .format()
            .flags()
            .contains(ff::format::Flags::GLOBAL_HEADER);

        let v_codec = ff::encoder::find_by_name(&enc.ffmpeg_name)
            .ok_or_else(|| format!("未找到视频编码器 {}", enc.ffmpeg_name))?;

        let v_stream_index;
        let v_ctx_raw = ff::codec::context::Context::new_with_codec(v_codec);
        let mut v_opts = ff::Dictionary::new();
        let sw_pix_fmt = if enc.requires_vaapi_upload {
            ff::format::Pixel::NV12
        } else if enc.codec == VideoCodec::Gif {
            ff::format::Pixel::RGB8
        } else {
            ff::format::Pixel::YUV420P
        };

        let target_bps = (target_kbps as usize) * 1000;
        let maxrate_bps = (maxrate_kbps as usize) * 1000;
        let bufsize_bps = (maxrate_bps.saturating_mul(2)).min(i32::MAX as usize);
        let gop = (fps * 2).max(30);

        let mut v_encoder = v_ctx_raw
            .encoder()
            .video()
            .map_err(|e| format!("创建视频编码器上下文失败: {e}"))?;

        v_encoder.set_width(width);
        v_encoder.set_height(height);
        v_encoder.set_time_base(ff::Rational(1, fps as i32));
        v_encoder.set_frame_rate(Some(ff::Rational(fps as i32, 1)));
        v_encoder.set_gop(gop);
        v_encoder.set_threading(ff::threading::Config {
            kind: ff::threading::Type::Frame,
            count: 0,
        });
        if global_header {
            v_encoder.set_flags(ff::codec::Flags::GLOBAL_HEADER);
        }

        if enc.codec != VideoCodec::Gif {
            unsafe {
                let raw = v_encoder.as_mut_ptr();
                (*raw).colorspace = sys::AVColorSpace::AVCOL_SPC_BT709;
                (*raw).color_primaries = sys::AVColorPrimaries::AVCOL_PRI_BT709;
                (*raw).color_trc = sys::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
                (*raw).color_range = sys::AVColorRange::AVCOL_RANGE_MPEG;
            }
        }

        if enc.requires_vaapi_upload {
            v_encoder.set_format(ff::format::Pixel::VAAPI);
            v_encoder.set_max_b_frames(0);
            v_encoder.set_bit_rate(target_bps);
            v_encoder.set_max_bit_rate(maxrate_bps);
            v_opts.set("rc_mode", "VBR");
            unsafe {
                let raw = v_encoder.as_mut_ptr();
                (*raw).rc_buffer_size = bufsize_bps as i32;
                setup_vaapi_frames(raw, width, height, vaapi_node)?;
            }
        } else if enc.codec == VideoCodec::Gif {
            v_encoder.set_format(ff::format::Pixel::RGB8);
        } else {
            v_encoder.set_format(ff::format::Pixel::YUV420P);
            let name = enc.ffmpeg_name.as_str();
            if use_explicit_bitrate {
                v_encoder.set_bit_rate(target_bps);
                v_encoder.set_max_bit_rate(maxrate_bps);
                unsafe {
                    (*v_encoder.as_mut_ptr()).rc_buffer_size = bufsize_bps as i32;
                }
                if name == "libx264" || name == "libx265" {
                    v_opts.set("preset", "fast");
                } else if name.contains("nvenc") {
                    v_opts.set("rc", "vbr");
                    v_opts.set("preset", "p4");
                    v_encoder.set_max_b_frames(0);
                }
            } else if name == "libx264" || name == "libx265" {
                v_opts.set("crf", &crf.clamp(12, 42).to_string());
                v_opts.set("preset", "fast");
                v_encoder.set_max_bit_rate(maxrate_bps);
                unsafe {
                    (*v_encoder.as_mut_ptr()).rc_buffer_size = bufsize_bps as i32;
                }
            } else if name == "libvpx-vp9" {
                v_opts.set("crf", &crf.clamp(12, 42).to_string());
                v_encoder.set_bit_rate(0);
                v_encoder.set_max_bit_rate(maxrate_bps);
                v_opts.set("deadline", "good");
                v_opts.set("cpu-used", "4");
                v_opts.set("row-mt", "1");
            } else if name == "libsvtav1" {
                v_opts.set("crf", &crf.saturating_add(6).clamp(18, 50).to_string());
                v_opts.set("preset", "7");
            } else if name == "libaom-av1" {
                v_opts.set("crf", &crf.saturating_add(6).clamp(18, 50).to_string());
                v_encoder.set_bit_rate(0);
                v_opts.set("cpu-used", "6");
                v_opts.set("row-mt", "1");
            } else if name.contains("nvenc") {
                v_opts.set("rc", "vbr");
                v_opts.set("cq", &crf.clamp(12, 40).to_string());
                v_opts.set("preset", "p4");
                v_encoder.set_bit_rate(0);
                v_encoder.set_max_bit_rate(maxrate_bps);
                v_encoder.set_max_b_frames(0);
                unsafe {
                    (*v_encoder.as_mut_ptr()).rc_buffer_size = bufsize_bps as i32;
                }
            } else if name.contains("qsv") {
                v_opts.set("global_quality", &crf.clamp(14, 40).to_string());
                v_encoder.set_max_bit_rate(maxrate_bps);
                unsafe {
                    (*v_encoder.as_mut_ptr()).rc_buffer_size = bufsize_bps as i32;
                }
            } else if name.contains("amf") {
                v_opts.set("rc", "vbr_peak");
                v_encoder.set_bit_rate(target_bps);
                v_encoder.set_max_bit_rate(maxrate_bps);
            } else if name.contains("videotoolbox") {
                let q = 100u32.saturating_sub(crf * 2).clamp(30, 85);
                v_encoder.set_bit_rate(target_bps);
                v_encoder.set_max_bit_rate(maxrate_bps);
                v_opts.set("q:v", &q.to_string());
            } else {
                v_encoder.set_bit_rate(target_bps);
                v_encoder.set_max_bit_rate(maxrate_bps);
                unsafe {
                    (*v_encoder.as_mut_ptr()).rc_buffer_size = bufsize_bps as i32;
                }
            }
        }

        let v_enc = v_encoder
            .open_with(v_opts)
            .map_err(|e| format!("打开视频编码器 {} 失败: {e}", enc.ffmpeg_name))?;

        {
            let mut vst = octx
                .add_stream(v_codec)
                .map_err(|e| format!("添加视频流失败: {e}"))?;
            vst.set_time_base(v_enc.time_base());
            vst.set_parameters(&v_enc);
            v_stream_index = vst.index();
        }

        let mut v_sws = ff::software::scaling::Context::get(
            ff::format::Pixel::RGBA,
            width,
            height,
            sw_pix_fmt,
            width,
            height,
            ff::software::scaling::Flags::BILINEAR,
        )
        .map_err(|e| format!("初始化 libswscale 失败: {e}"))?;

        if enc.codec != VideoCodec::Gif {
            unsafe {
                let src_tbl = sys::sws_getCoefficients(sys::SWS_CS_ITU709);
                let dst_tbl = sys::sws_getCoefficients(sys::SWS_CS_ITU709);
                sys::sws_setColorspaceDetails(
                    v_sws.as_mut_ptr(),
                    src_tbl,
                    1,
                    dst_tbl,
                    0,
                    0,
                    1 << 16,
                    1 << 16,
                );
            }
        }

        let v_rgba_frame = ff::frame::Video::new(ff::format::Pixel::RGBA, width, height);
        let v_sw_frame = ff::frame::Video::new(sw_pix_fmt, width, height);
        let v_hw_frame = if enc.requires_vaapi_upload {
            Some(ff::frame::Video::empty())
        } else {
            None
        };

        // 可选音频流（AAC / Opus，直接从内存 f32 PCM 重采样）
        let audio = if has_audio && enc.codec != VideoCodec::Gif {
            let (a_codec, pref_sr) = if enc.codec == VideoCodec::Vp9 {
                let c = ff::encoder::find_by_name("libopus")
                    .or_else(|| ff::encoder::find(ff::codec::Id::OPUS))
                    .ok_or_else(|| "未找到 Opus 音频编码器".to_owned())?;
                (c, 48_000u32)
            } else {
                let c = ff::encoder::find_by_name("aac")
                    .or_else(|| ff::encoder::find(ff::codec::Id::AAC))
                    .ok_or_else(|| "未找到 AAC 音频编码器".to_owned())?;
                (c, if audio_in_sr == 44_100 { 44_100 } else { 48_000 })
            };
            let sfmt = pick_audio_sample_fmt(&a_codec);
            let out_sr = pick_audio_sample_rate(&a_codec, pref_sr);
            let is_var = a_codec
                .capabilities()
                .contains(ff::codec::Capabilities::VARIABLE_FRAME_SIZE);

            let a_ctx = ff::codec::context::Context::new_with_codec(a_codec);
            let mut a_encoder = a_ctx
                .encoder()
                .audio()
                .map_err(|e| format!("创建音频编码器上下文失败: {e}"))?;
            a_encoder.set_format(sfmt);
            a_encoder.set_rate(out_sr as i32);
            a_encoder.set_channel_layout(ff::ChannelLayout::STEREO);
            a_encoder.set_bit_rate(192_000);
            a_encoder.set_time_base(ff::Rational(1, out_sr as i32));
            if global_header {
                a_encoder.set_flags(ff::codec::Flags::GLOBAL_HEADER);
            }
            let a_enc = a_encoder
                .open()
                .map_err(|e| format!("打开音频编码器失败: {e}"))?;

            let stream_index = {
                let mut ast = octx
                    .add_stream(a_codec)
                    .map_err(|e| format!("添加音频流失败: {e}"))?;
                ast.set_time_base(a_enc.time_base());
                ast.set_parameters(&a_enc);
                ast.index()
            };

            let swr = ff::software::resampling::Context::get(
                ff::format::Sample::F32(ff::format::sample::Type::Packed),
                ff::ChannelLayout::STEREO,
                audio_in_sr,
                sfmt,
                ff::ChannelLayout::STEREO,
                out_sr,
            )
            .map_err(|e| format!("初始化 libswresample 失败: {e}"))?;

            let frame_size = if a_enc.frame_size() > 0 {
                a_enc.frame_size() as usize
            } else {
                1024
            };
            Some(AudioEncodeState {
                enc: a_enc,
                stream_index,
                swr,
                frame_size,
                sample_rate: out_sr,
                sample_fmt: sfmt,
                in_sample_rate: audio_in_sr.max(1),
                next_pts: 0,
                is_variable_frame_size: is_var,
            })
        } else {
            None
        };

        let mut mux_opts = ff::Dictionary::new();
        if matches!(
            enc.codec,
            VideoCodec::H264 | VideoCodec::H265 | VideoCodec::Av1
        ) {
            mux_opts.set("movflags", "+faststart");
        }
        octx.write_header_with(mux_opts)
            .map_err(|e| format!("写入容器头失败: {e}"))?;

        Ok(Self {
            octx,
            v_enc,
            v_stream_index,
            v_sws,
            v_rgba_frame,
            v_sw_frame,
            v_hw_frame,
            uses_vaapi: enc.requires_vaapi_upload,
            width,
            height,
            next_v_pts: 0,
            audio,
            pkt: ff::Packet::empty(),
        })
    }

    pub fn write_video_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let row_bytes = (self.width * 4) as usize;
        let stride = self.v_rgba_frame.stride(0);
        let dst = self.v_rgba_frame.data_mut(0);
        for y in 0..self.height as usize {
            let s0 = y * row_bytes;
            let d0 = y * stride;
            dst[d0..d0 + row_bytes].copy_from_slice(&rgba[s0..s0 + row_bytes]);
        }

        self.v_sws
            .run(&self.v_rgba_frame, &mut self.v_sw_frame)
            .map_err(|e| format!("色彩空间转换失败: {e}"))?;

        if self.uses_vaapi {
            let hw = self
                .v_hw_frame
                .as_mut()
                .ok_or_else(|| "VAAPI 硬件帧未初始化".to_owned())?;
            unsafe {
                sys::av_frame_unref(hw.as_mut_ptr());
                let raw_ctx = self.v_enc.as_mut_ptr();
                let ret = sys::av_hwframe_get_buffer((*raw_ctx).hw_frames_ctx, hw.as_mut_ptr(), 0);
                if ret < 0 {
                    return Err(av_err_string("分配 VAAPI 硬件帧失败", ret));
                }
                let ret = sys::av_hwframe_transfer_data(
                    hw.as_mut_ptr(),
                    self.v_sw_frame.as_ptr(),
                    0,
                );
                if ret < 0 {
                    return Err(av_err_string("上传视频帧到 VAAPI 失败", ret));
                }
            }
            hw.set_pts(Some(self.next_v_pts));
            self.next_v_pts += 1;
            self.v_enc
                .send_frame(hw)
                .map_err(|e| format!("送入 VAAPI 编码器失败: {e}"))?;
        } else {
            self.v_sw_frame.set_pts(Some(self.next_v_pts));
            self.next_v_pts += 1;
            self.v_enc
                .send_frame(&self.v_sw_frame)
                .map_err(|e| format!("送入视频编码器失败: {e}"))?;
        }
        drain_video_packets(&mut self.v_enc, &mut self.octx, self.v_stream_index, &mut self.pkt)
    }

    pub fn write_audio_all(&mut self, interleaved_stereo: &[f32]) -> Result<(), String> {
        let Some(audio) = self.audio.as_mut() else {
            return Ok(());
        };
        let total_in_frames = interleaved_stereo.len() / 2;
        if total_in_frames == 0 {
            return Ok(());
        }

        // 先整体重采样为目标格式（内存占用极小：3 分钟 48kHz stereo f32 ≈ 69MB），再按精确 frame_size 切帧送编码
        let mut src = ff::frame::Audio::new(
            ff::format::Sample::F32(ff::format::sample::Type::Packed),
            total_in_frames,
            ff::ChannelLayout::STEREO,
        );
        src.set_rate(audio.in_sample_rate);
        let src_bytes = unsafe {
            std::slice::from_raw_parts(interleaved_stereo.as_ptr().cast::<u8>(), total_in_frames * 8)
        };
        src.data_mut(0)[..src_bytes.len()].copy_from_slice(src_bytes);

        let est_out = ((total_in_frames as u64 * audio.sample_rate as u64)
            / audio.in_sample_rate as u64) as usize
            + 4096;
        let mut resampled = ff::frame::Audio::new(
            audio.sample_fmt,
            est_out,
            ff::ChannelLayout::STEREO,
        );
        resampled.set_rate(audio.sample_rate);
        let _delay = audio
            .swr
            .run(&src, &mut resampled)
            .map_err(|e| format!("音频重采样失败: {e}"))?;
        let produced = resampled.samples();
        let bps = audio.sample_fmt.bytes();
        let planar = audio.sample_fmt.is_planar();
        let chunk = audio.frame_size;

        let mut pos = 0usize;
        while pos < produced {
            let take = (produced - pos).min(chunk);
            let out_samples = if take < chunk && audio.is_variable_frame_size {
                take
            } else {
                chunk
            };
            let mut frame = ff::frame::Audio::new(
                audio.sample_fmt,
                out_samples,
                ff::ChannelLayout::STEREO,
            );
            frame.set_rate(audio.sample_rate);
            if planar {
                for ch in 0..2 {
                    let s_off = pos * bps;
                    let len = take * bps;
                    let dst = frame.data_mut(ch);
                    dst[..len].copy_from_slice(&resampled.data(ch)[s_off..s_off + len]);
                    if take < out_samples {
                        dst[len..out_samples * bps].fill(0);
                    }
                }
            } else {
                let frame_stride = 2 * bps;
                let s_off = pos * frame_stride;
                let len = take * frame_stride;
                let dst = frame.data_mut(0);
                dst[..len].copy_from_slice(&resampled.data(0)[s_off..s_off + len]);
                if take < out_samples {
                    dst[len..out_samples * frame_stride].fill(0);
                }
            }
            frame.set_pts(Some(audio.next_pts));
            audio.next_pts += out_samples as i64;
            audio
                .enc
                .send_frame(&frame)
                .map_err(|e| format!("送入音频编码器失败: {e}"))?;
            drain_audio_packets(&mut audio.enc, &mut self.octx, audio.stream_index, &mut self.pkt)?;
            pos += take;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        self.v_enc
            .send_eof()
            .map_err(|e| format!("冲刷视频编码器失败: {e}"))?;
        drain_video_packets(
            &mut self.v_enc,
            &mut self.octx,
            self.v_stream_index,
            &mut self.pkt,
        )?;
        if let Some(audio) = self.audio.as_mut() {
            audio
                .enc
                .send_eof()
                .map_err(|e| format!("冲刷音频编码器失败: {e}"))?;
            drain_audio_packets(
                &mut audio.enc,
                &mut self.octx,
                audio.stream_index,
                &mut self.pkt,
            )?;
        }
        self.octx
            .write_trailer()
            .map_err(|e| format!("写入容器尾失败: {e}"))?;
        Ok(())
    }
}

fn drain_video_packets(
    enc: &mut ff::encoder::Video,
    octx: &mut ff::format::context::Output,
    stream_index: usize,
    pkt: &mut ff::Packet,
) -> Result<(), String> {
    let enc_tb = enc.time_base();
    let st_tb = octx.stream(stream_index).unwrap().time_base();
    while enc.receive_packet(pkt).is_ok() {
        pkt.set_stream(stream_index);
        pkt.rescale_ts(enc_tb, st_tb);
        pkt.write_interleaved(octx)
            .map_err(|e| format!("写入视频包失败: {e}"))?;
    }
    Ok(())
}

fn drain_audio_packets(
    enc: &mut ff::encoder::Audio,
    octx: &mut ff::format::context::Output,
    stream_index: usize,
    pkt: &mut ff::Packet,
) -> Result<(), String> {
    let enc_tb = enc.time_base();
    let st_tb = octx.stream(stream_index).unwrap().time_base();
    while enc.receive_packet(pkt).is_ok() {
        pkt.set_stream(stream_index);
        pkt.rescale_ts(enc_tb, st_tb);
        pkt.write_interleaved(octx)
            .map_err(|e| format!("写入音频包失败: {e}"))?;
    }
    Ok(())
}

unsafe fn setup_vaapi_frames(
    raw_ctx: *mut sys::AVCodecContext,
    width: u32,
    height: u32,
    vaapi_node: Option<&str>,
) -> Result<(), String> {
    let mut hw_device_ctx: *mut sys::AVBufferRef = ptr::null_mut();
    let c_node = vaapi_node.and_then(|s| CString::new(s).ok());
    let node_ptr = c_node.as_ref().map_or(ptr::null(), |s| s.as_ptr());
    let ret = unsafe {
        sys::av_hwdevice_ctx_create(
            &mut hw_device_ctx,
            sys::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
            node_ptr,
            ptr::null_mut(),
            0,
        )
    };
    if ret < 0 {
        return Err(av_err_string("初始化 VAAPI 硬件设备失败", ret));
    }

    let hw_frames_ref = unsafe { sys::av_hwframe_ctx_alloc(hw_device_ctx) };
    unsafe { sys::av_buffer_unref(&mut hw_device_ctx) };
    if hw_frames_ref.is_null() {
        return Err("分配 VAAPI 帧上下文失败".to_owned());
    }

    unsafe {
        let frames_ctx = (*hw_frames_ref).data as *mut sys::AVHWFramesContext;
        (*frames_ctx).format = sys::AVPixelFormat::AV_PIX_FMT_VAAPI;
        (*frames_ctx).sw_format = sys::AVPixelFormat::AV_PIX_FMT_NV12;
        (*frames_ctx).width = width as i32;
        (*frames_ctx).height = height as i32;
        (*frames_ctx).initial_pool_size = 8;

        let init_ret = sys::av_hwframe_ctx_init(hw_frames_ref);
        if init_ret < 0 {
            let mut tmp = hw_frames_ref;
            sys::av_buffer_unref(&mut tmp);
            return Err(av_err_string("初始化 VAAPI 帧池失败", init_ret));
        }
        (*raw_ctx).hw_frames_ctx = sys::av_buffer_ref(hw_frames_ref);
        let mut tmp = hw_frames_ref;
        sys::av_buffer_unref(&mut tmp);
        if (*raw_ctx).hw_frames_ctx.is_null() {
            return Err("引用 VAAPI 帧池失败".to_owned());
        }
    }
    Ok(())
}

/// 基于 `ffmpeg-next` 的背景 PV 视频流式解码器（cover 等比裁剪 + 目标 FPS 采样）。
pub struct LinkedPvDecoder {
    ictx: ff::format::context::Input,
    dec: ff::decoder::Video,
    video_stream_index: usize,
    stream_tb: ff::Rational,
    sws: Option<ff::software::scaling::Context>,
    last_src_spec: Option<(u32, u32, ff::format::Pixel)>,
    crop: (usize, usize),
    rgba_buf: ff::frame::Video,
    frame: ff::frame::Video,
    sw_frame: ff::frame::Video,
    out_w: u32,
    out_h: u32,
    start_sec: f64,
    fps: f64,
    frame_idx: i64,
    eof: bool,
    has_cur: bool,
    cur_rgba: Vec<u8>,
    cur_pts_sec: f64,
    has_next: bool,
    next_rgba: Vec<u8>,
    next_pts_sec: f64,
}

unsafe impl Send for LinkedPvDecoder {}

impl LinkedPvDecoder {
    pub fn open(
        path: &Path,
        start_sec: f64,
        fps: u32,
        out_w: u32,
        out_h: u32,
        hw_decode: bool,
    ) -> Option<Self> {
        ensure_init();
        let mut ictx = ff::format::input(path).ok()?;
        let stream = ictx.streams().best(ff::media::Type::Video)?;
        let video_stream_index = stream.index();
        let stream_tb = stream.time_base();
        let params = stream.parameters();

        let mut ctx = ff::codec::context::Context::from_parameters(params).ok()?;
        ctx.set_threading(ff::threading::Config {
            kind: ff::threading::Type::Frame,
            count: 0,
        });

        let mut hw_dev: *mut sys::AVBufferRef = ptr::null_mut();
        if hw_decode {
            let order = [
                sys::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA,
                sys::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                sys::AVHWDeviceType::AV_HWDEVICE_TYPE_VIDEOTOOLBOX,
                sys::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA,
                sys::AVHWDeviceType::AV_HWDEVICE_TYPE_QSV,
            ];
            for kind in order {
                let ret = unsafe {
                    sys::av_hwdevice_ctx_create(&mut hw_dev, kind, ptr::null(), ptr::null_mut(), 0)
                };
                if ret >= 0 && !hw_dev.is_null() {
                    unsafe {
                        (*ctx.as_mut_ptr()).hw_device_ctx = sys::av_buffer_ref(hw_dev);
                    }
                    break;
                }
            }
        }
        let dec = match ctx.decoder().video() {
            Ok(d) => {
                if !hw_dev.is_null() {
                    unsafe { sys::av_buffer_unref(&mut hw_dev) };
                }
                d
            }
            Err(_) => {
                if !hw_dev.is_null() {
                    unsafe { sys::av_buffer_unref(&mut hw_dev) };
                }
                // 硬解失败回退软解
                let params2 = ictx.stream(video_stream_index)?.parameters();
                let mut ctx2 = ff::codec::context::Context::from_parameters(params2).ok()?;
                ctx2.set_threading(ff::threading::Config {
                    kind: ff::threading::Type::Frame,
                    count: 0,
                });
                ctx2.decoder().video().ok()?
            }
        };

        let clamped_start = start_sec.max(0.0);
        if clamped_start > 0.001 {
            let ts = (clamped_start * f64::from(sys::AV_TIME_BASE)) as i64;
            let _ = ictx.seek(ts, ..ts);
        }

        let frame_bytes = (out_w as usize) * (out_h as usize) * 4;
        Some(Self {
            ictx,
            dec,
            video_stream_index,
            stream_tb,
            sws: None,
            last_src_spec: None,
            crop: (0, 0),
            rgba_buf: ff::frame::Video::empty(),
            frame: ff::frame::Video::empty(),
            sw_frame: ff::frame::Video::empty(),
            out_w,
            out_h,
            start_sec: clamped_start,
            fps: f64::from(fps.max(1)),
            frame_idx: 0,
            eof: false,
            has_cur: false,
            cur_rgba: vec![0u8; frame_bytes],
            cur_pts_sec: 0.0,
            has_next: false,
            next_rgba: vec![0u8; frame_bytes],
            next_pts_sec: 0.0,
        })
    }

    fn decode_one(&mut self, dst: &mut [u8]) -> Option<f64> {
        loop {
            if self.dec.receive_frame(&mut self.frame).is_ok() {
                let is_hw = unsafe { !(*self.frame.as_ptr()).hw_frames_ctx.is_null() };
                let src_ref = if is_hw {
                    unsafe {
                        sys::av_frame_unref(self.sw_frame.as_mut_ptr());
                        if sys::av_hwframe_transfer_data(
                            self.sw_frame.as_mut_ptr(),
                            self.frame.as_ptr(),
                            0,
                        ) < 0
                        {
                            continue;
                        }
                    }
                    &self.sw_frame
                } else {
                    &self.frame
                };

                let spec = (src_ref.width(), src_ref.height(), src_ref.format());
                if self.last_src_spec != Some(spec) {
                    let scale = (self.out_w as f64 / spec.0.max(1) as f64)
                        .max(self.out_h as f64 / spec.1.max(1) as f64);
                    let tw = ((spec.0 as f64 * scale).round() as u32).max(self.out_w);
                    let th = ((spec.1 as f64 * scale).round() as u32).max(self.out_h);
                    self.crop = (((tw - self.out_w) / 2) as usize, ((th - self.out_h) / 2) as usize);
                    self.rgba_buf = ff::frame::Video::new(ff::format::Pixel::RGBA, tw, th);
                    self.sws = ff::software::scaling::Context::get(
                        spec.2,
                        spec.0,
                        spec.1,
                        ff::format::Pixel::RGBA,
                        tw,
                        th,
                        ff::software::scaling::Flags::BILINEAR,
                    )
                    .ok();
                    self.last_src_spec = Some(spec);
                }
                let sws = self.sws.as_mut()?;
                sws.run(src_ref, &mut self.rgba_buf).ok()?;

                let stride = self.rgba_buf.stride(0);
                let row_bytes = (self.out_w * 4) as usize;
                let data = self.rgba_buf.data(0);
                let (cx, cy) = self.crop;
                for y in 0..self.out_h as usize {
                    let s0 = (cy + y) * stride + cx * 4;
                    let d0 = y * row_bytes;
                    dst[d0..d0 + row_bytes].copy_from_slice(&data[s0..s0 + row_bytes]);
                }

                let pts = self
                    .frame
                    .timestamp()
                    .unwrap_or(0);
                return Some(pts as f64 * f64::from(self.stream_tb));
            }
            if self.eof {
                return None;
            }
            let mut sent = false;
            for (stream, packet) in self.ictx.packets() {
                if stream.index() == self.video_stream_index {
                    let _ = self.dec.send_packet(&packet);
                    sent = true;
                    break;
                }
            }
            if !sent {
                self.eof = true;
                let _ = self.dec.send_eof();
            }
        }
    }

    pub fn next_frame(&mut self, out_rgba: &mut [u8]) -> bool {
        let target = self.start_sec + (self.frame_idx as f64 / self.fps);
        if !self.has_cur {
            let mut buf = std::mem::take(&mut self.cur_rgba);
            let Some(pts) = self.decode_one(&mut buf) else {
                self.cur_rgba = buf;
                return false;
            };
            self.cur_rgba = buf;
            self.cur_pts_sec = pts;
            self.has_cur = true;
        }
        loop {
            if !self.has_next {
                let mut buf = std::mem::take(&mut self.next_rgba);
                let Some(pts) = self.decode_one(&mut buf) else {
                    self.next_rgba = buf;
                    break;
                };
                self.next_rgba = buf;
                self.next_pts_sec = pts;
                self.has_next = true;
            }
            if self.next_pts_sec <= target + 1e-4 {
                std::mem::swap(&mut self.cur_rgba, &mut self.next_rgba);
                self.cur_pts_sec = self.next_pts_sec;
                self.has_next = false;
            } else {
                break;
            }
        }
        let len = out_rgba.len().min(self.cur_rgba.len());
        out_rgba[..len].copy_from_slice(&self.cur_rgba[..len]);
        self.frame_idx += 1;
        true
    }
}
