/**
 * MapperDX 跨浏览器 / 跨平台网页端视频导出引擎（零外部依赖）。
 *
 * 三级自适应管线：
 * 1. WebCodecs (VideoEncoder + AudioEncoder) + 内置 MP4 / WebM Muxer（确定性逐帧高速渲染，faststart 可拖动）
 * 2. 纯 JS GIF89a 编码器（Bayer 有序抖动 + LZW，全浏览器 100% 可用）
 * 3. MediaRecorder 兼容回退（captureStream + Web Audio 混音流，覆盖旧浏览器与移动端 WebView）
 */

// ---------------------------------------------------------------------------
// 通用工具
// ---------------------------------------------------------------------------

function recommendedBitrateBps(width, height, fps, crf, codec) {
  const pps = width * height * fps;
  const refPps = 1920 * 1080 * 60;
  const resScale = Math.pow(Math.max(0.05, pps / refPps), 0.82);
  const crfClamped = Math.min(36, Math.max(10, Number(crf) || 20));
  const qualityScale = Math.pow(2, (20 - crfClamped) / 6);
  const factor =
    codec === "H265" ? 0.72 : codec === "Vp9" ? 0.7 : codec === "Av1" ? 0.62 : 1.0;
  const kbps = Math.min(48_000, Math.max(1_500, Math.round(10_000 * resScale * qualityScale * factor)));
  return kbps * 1000;
}

function toUint8ArrayCopy(src) {
  if (src instanceof Uint8Array) return src.slice();
  if (ArrayBuffer.isView(src)) {
    return new Uint8Array(src.buffer, src.byteOffset, src.byteLength).slice();
  }
  return new Uint8Array(src.slice(0));
}

function concatBytes(parts) {
  let total = 0;
  for (let i = 0; i < parts.length; i++) total += parts[i].byteLength;
  const out = new Uint8Array(total);
  let off = 0;
  for (let i = 0; i < parts.length; i++) {
    out.set(parts[i], off);
    off += parts[i].byteLength;
  }
  return out;
}

function u16BE(v) {
  return new Uint8Array([(v >>> 8) & 0xff, v & 0xff]);
}

function u32BE(v) {
  return new Uint8Array([(v >>> 24) & 0xff, (v >>> 16) & 0xff, (v >>> 8) & 0xff, v & 0xff]);
}

function u64BE(v) {
  const hi = Math.floor(v / 0x100000000);
  const lo = v >>> 0;
  return new Uint8Array([
    (hi >>> 24) & 0xff, (hi >>> 16) & 0xff, (hi >>> 8) & 0xff, hi & 0xff,
    (lo >>> 24) & 0xff, (lo >>> 16) & 0xff, (lo >>> 8) & 0xff, lo & 0xff,
  ]);
}

function ascii(s) {
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i) & 0x7f;
  return out;
}

function mp4Box(type, ...payloads) {
  let size = 8;
  for (const p of payloads) size += p.byteLength;
  const out = new Uint8Array(size);
  out.set(u32BE(size), 0);
  out.set(ascii(type), 4);
  let off = 8;
  for (const p of payloads) {
    out.set(p, off);
    off += p.byteLength;
  }
  return out;
}

function mp4FullBox(type, version, flags, ...payloads) {
  const hdr = new Uint8Array(4);
  hdr[0] = version & 0xff;
  hdr[1] = (flags >>> 16) & 0xff;
  hdr[2] = (flags >>> 8) & 0xff;
  hdr[3] = flags & 0xff;
  return mp4Box(type, hdr, ...payloads);
}

// ---------------------------------------------------------------------------
// 能力探测
// ---------------------------------------------------------------------------

const VIDEO_CODEC_CANDIDATES = {
  H264: [
    "avc1.640033",
    "avc1.64002a",
    "avc1.640028",
    "avc1.4d002a",
    "avc1.4d001f",
    "avc1.42e01f",
  ],
  H265: ["hvc1.1.6.L123.B0", "hev1.1.6.L123.B0", "hvc1.1.6.L93.B0"],
  Vp9: ["vp09.00.41.08", "vp09.00.31.08", "vp09.00.10.08"],
  Av1: ["av01.0.08M.08", "av01.0.05M.08", "av01.0.04M.08"],
};

const MEDIA_RECORDER_CANDIDATES = [
  { mime: "video/mp4;codecs=avc1.42E01E,mp4a.40.2", codec: "H264", ext: "mp4", label: "MediaRecorder (MP4/H.264)" },
  { mime: "video/mp4", codec: "H264", ext: "mp4", label: "MediaRecorder (MP4)" },
  { mime: "video/webm;codecs=vp9,opus", codec: "Vp9", ext: "webm", label: "MediaRecorder (WebM/VP9)" },
  { mime: "video/webm;codecs=vp8,opus", codec: "Vp9", ext: "webm", label: "MediaRecorder (WebM/VP8)" },
  { mime: "video/webm", codec: "Vp9", ext: "webm", label: "MediaRecorder (WebM)" },
];

function hasWebCodecsApi() {
  return (
    typeof globalThis.VideoEncoder === "function" &&
    typeof globalThis.VideoFrame === "function" &&
    typeof globalThis.EncodedVideoChunk === "function"
  );
}

function hasAudioEncoderApi() {
  return (
    typeof globalThis.AudioEncoder === "function" &&
    typeof globalThis.AudioData === "function"
  );
}

async function probeVideoCandidate(codecKey, width, height, fps, bitrate, hwAccel) {
  const candidates = VIDEO_CODEC_CANDIDATES[codecKey] || [];
  for (const codec of candidates) {
    const cfg = {
      codec,
      width,
      height,
      bitrate,
      framerate: fps,
      hardwareAcceleration: hwAccel,
      latencyMode: "quality",
    };
    if (codecKey === "H264") cfg.avc = { format: "avc" };
    if (codecKey === "H265") cfg.hevc = { format: "hevc" };
    try {
      const support = await VideoEncoder.isConfigSupported(cfg);
      if (support?.supported) {
        return { config: cfg, codecString: codec };
      }
    } catch {
      // 忽略当前浏览器不认识的参数
    }
  }
  return null;
}

async function probeAudioCandidate(codecString, sampleRate = 48000, bitrate = 192_000) {
  if (!hasAudioEncoderApi()) return null;
  const cfg = {
    codec: codecString,
    numberOfChannels: 2,
    sampleRate,
    bitrate,
  };
  try {
    const support = await AudioEncoder.isConfigSupported(cfg);
    if (support?.supported) return cfg;
  } catch {
    // ignore
  }
  return null;
}

export async function probeWebVideoEncoders(width = 1080, height = 1080, fps = 60) {
  const w = Math.max(256, Math.min(1920, width)) & ~1;
  const h = Math.max(256, Math.min(1920, height)) & ~1;
  const encoders = [];
  const hwaccels = [];

  if (hasWebCodecsApi()) {
    const bitrate = recommendedBitrateBps(w, h, fps, 20, "H264");
    const aacOk = Boolean(await probeAudioCandidate("mp4a.40.2", 48000));
    const opusOk = Boolean(await probeAudioCandidate("opus", 48000));
    if (aacOk) hwaccels.push("AAC");
    if (opusOk) hwaccels.push("Opus");

    for (const codecKey of ["H264", "H265", "Vp9", "Av1"]) {
      const hw = await probeVideoCandidate(codecKey, w, h, fps, bitrate, "prefer-hardware");
      const sw = await probeVideoCandidate(codecKey, w, h, fps, bitrate, "prefer-software");
      if (hw) {
        encoders.push({
          ffmpeg_name: `webcodecs_${codecKey.toLowerCase()}_hw`,
          codec: codecKey,
          is_hardware: true,
          backend_label: `WebCodecs (${hw.codecString})`,
          requires_vaapi_upload: false,
        });
      }
      if (sw && (!hw || sw.codecString !== hw.codecString || codecKey === "H264" || codecKey === "Vp9")) {
        encoders.push({
          ffmpeg_name: `webcodecs_${codecKey.toLowerCase()}_sw`,
          codec: codecKey,
          is_hardware: false,
          backend_label: `WebCodecs SW (${sw.codecString})`,
          requires_vaapi_upload: false,
        });
      }
    }
    if (encoders.some((e) => e.is_hardware)) {
      hwaccels.unshift("WebCodecs HW");
    }
  } else if (typeof globalThis.MediaRecorder === "function") {
    for (const cand of MEDIA_RECORDER_CANDIDATES) {
      try {
        if (MediaRecorder.isTypeSupported(cand.mime)) {
          encoders.push({
            ffmpeg_name: `mediarecorder_${cand.codec.toLowerCase()}`,
            codec: cand.codec,
            is_hardware: false,
            backend_label: cand.label,
            requires_vaapi_upload: false,
          });
          break;
        }
      } catch {
        // ignore
      }
    }
  }

  // 纯 JS GIF89a 编码器 100% 跨浏览器可用
  encoders.push({
    ffmpeg_name: "gif89a_js",
    codec: "Gif",
    is_hardware: false,
    backend_label: "Web GIF89a",
    requires_vaapi_upload: false,
  });

  const backend = hasWebCodecsApi()
    ? "webcodecs"
    : typeof globalThis.MediaRecorder === "function"
      ? "mediarecorder"
      : "gif";

  return {
    ffmpeg_available: encoders.length > 0,
    linked_available: false,
    binary_available: false,
    backend,
    hwaccels,
    encoders,
  };
}

// ---------------------------------------------------------------------------
// 离线音频混音（OfflineAudioContext）与 WAV 编码
// ---------------------------------------------------------------------------

export async function mixOfflineAudioBuffer({
  bgmBuffer,
  sfxEvents,
  sfxBuffers,
  sfxNormGains,
  startSec,
  endSec,
  bgmVolume = 0.85,
  sfxVolume = 0.75,
  sampleRate = 48000,
}) {
  const duration = Math.max(0.2, endSec - startSec);
  const totalSamples = Math.max(1, Math.ceil(duration * sampleRate));
  const OfflineCtx = globalThis.OfflineAudioContext || globalThis.webkitOfflineAudioContext;
  if (!OfflineCtx) {
    throw new Error("当前浏览器不支持 OfflineAudioContext 离线混音");
  }
  const ctx = new OfflineCtx(2, totalSamples, sampleRate);

  const limiter = ctx.createDynamicsCompressor();
  limiter.threshold.value = -2;
  limiter.knee.value = 4;
  limiter.ratio.value = 12;
  limiter.attack.value = 0.002;
  limiter.release.value = 0.06;
  limiter.connect(ctx.destination);

  if (bgmBuffer && bgmVolume > 0.001) {
    const src = ctx.createBufferSource();
    const gain = ctx.createGain();
    src.buffer = bgmBuffer;
    gain.gain.value = bgmVolume;
    src.connect(gain);
    gain.connect(limiter);
    const offset = Math.max(0, startSec);
    if (offset < bgmBuffer.duration) {
      src.start(0, offset, Math.min(duration, bgmBuffer.duration - offset));
    }
  }

  if (sfxEvents && sfxBuffers && sfxVolume > 0.001) {
    const sfxLimiter = ctx.createDynamicsCompressor();
    sfxLimiter.threshold.value = -6;
    sfxLimiter.knee.value = 6;
    sfxLimiter.ratio.value = 12;
    sfxLimiter.attack.value = 0.002;
    sfxLimiter.release.value = 0.08;
    sfxLimiter.connect(limiter);

    const sfxBus = ctx.createGain();
    sfxBus.gain.value = sfxVolume;
    sfxBus.connect(sfxLimiter);

    for (let i = 0; i < sfxEvents.length; i++) {
      const [evSec, kind, gainVal] = sfxEvents[i];
      if (evSec < startSec - 0.02 || evSec > endSec) continue;
      const buf = sfxBuffers.get(kind);
      if (!buf) continue;
      const src = ctx.createBufferSource();
      const gain = ctx.createGain();
      src.buffer = buf;
      const norm = sfxNormGains?.get(kind) ?? 1.0;
      gain.gain.value = (gainVal ?? 0.85) * norm;
      src.connect(gain);
      gain.connect(sfxBus);
      const when = Math.max(0, evSec - startSec);
      const skip = evSec < startSec ? Math.min(buf.duration, startSec - evSec) : 0;
      if (skip < buf.duration) {
        src.start(when, skip);
      }
    }
  }

  return ctx.startRendering();
}

export function encodeWav16Stereo(audioBuffer) {
  const sr = audioBuffer.sampleRate;
  const frames = audioBuffer.length;
  const ch0 = audioBuffer.getChannelData(0);
  const ch1 = audioBuffer.numberOfChannels > 1 ? audioBuffer.getChannelData(1) : ch0;
  const dataBytes = frames * 4;
  const buf = new ArrayBuffer(44 + dataBytes);
  const view = new DataView(buf);

  const writeStr = (off, s) => {
    for (let i = 0; i < s.length; i++) view.setUint8(off + i, s.charCodeAt(i));
  };
  writeStr(0, "RIFF");
  view.setUint32(4, 36 + dataBytes, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 2, true); // Stereo
  view.setUint32(24, sr, true);
  view.setUint32(28, sr * 4, true);
  view.setUint16(32, 4, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, dataBytes, true);

  let off = 44;
  for (let i = 0; i < frames; i++) {
    let l = ch0[i];
    let r = ch1[i];
    if (l > 1) l = 1;
    else if (l < -1) l = -1;
    if (r > 1) r = 1;
    else if (r < -1) r = -1;
    view.setInt16(off, l < 0 ? l * 0x8000 : l * 0x7fff, true);
    view.setInt16(off + 2, r < 0 ? r * 0x8000 : r * 0x7fff, true);
    off += 4;
  }
  return new Uint8Array(buf);
}

// ---------------------------------------------------------------------------
// 轻量零依赖 MP4 (ISO BMFF) Muxer（faststart + H.264/H.265/AV1 + AAC）
// ---------------------------------------------------------------------------

function annexBToLengthPrefixed(data) {
  // 如果已是 length-prefixed AVCC/HVCC 则原样返回
  const isAnnexB =
    (data.byteLength >= 4 && data[0] === 0 && data[1] === 0 && data[2] === 0 && data[3] === 1) ||
    (data.byteLength >= 3 && data[0] === 0 && data[1] === 0 && data[2] === 1);
  if (!isAnnexB) return { data, nals: null };

  const nals = [];
  let i = 0;
  const len = data.byteLength;
  while (i < len) {
    while (i + 2 < len && data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 0) i++;
    if (i + 2 < len && data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 1) {
      i += 3;
    } else if (i + 3 < len && data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 0 && data[i + 3] === 1) {
      i += 4;
    } else {
      i++;
      continue;
    }
    const start = i;
    while (i < len) {
      if (i + 2 < len && data[i] === 0 && data[i + 1] === 0 && (data[i + 2] === 1 || (i + 3 < len && data[i + 2] === 0 && data[i + 3] === 1))) {
        break;
      }
      i++;
    }
    if (i > start) nals.push(data.subarray(start, i));
  }
  const chunks = [];
  for (const nal of nals) {
    chunks.push(u32BE(nal.byteLength), nal);
  }
  return { data: concatBytes(chunks), nals };
}

function buildAvcCFromNals(nals) {
  const sps = [];
  const pps = [];
  for (const nal of nals) {
    const t = nal[0] & 0x1f;
    if (t === 7) sps.push(nal);
    else if (t === 8) pps.push(nal);
  }
  if (sps.length === 0 || pps.length === 0) return null;
  const parts = [
    new Uint8Array([1, sps[0][1] || 0x64, sps[0][2] || 0, sps[0][3] || 0x2a, 0xff]),
    new Uint8Array([0xe0 | (sps.length & 0x1f)]),
  ];
  for (const s of sps) parts.push(u16BE(s.byteLength), s);
  parts.push(new Uint8Array([pps.length & 0xff]));
  for (const p of pps) parts.push(u16BE(p.byteLength), p);
  return concatBytes(parts);
}

function esdsDescriptor(tag, payload) {
  const len = payload.byteLength;
  const lenBytes = [
    ((len >>> 21) & 0x7f) | 0x80,
    ((len >>> 14) & 0x7f) | 0x80,
    ((len >>> 7) & 0x7f) | 0x80,
    len & 0x7f,
  ];
  const out = new Uint8Array(1 + 4 + len);
  out[0] = tag;
  out.set(lenBytes, 1);
  out.set(payload, 5);
  return out;
}

function buildEsdsBox(audioConfig, sampleRate) {
  let asc = audioConfig;
  if (!asc || asc.byteLength === 0) {
    // 默认生成 AAC-LC 立体声 AudioSpecificConfig
    const srTable = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let idx = srTable.indexOf(sampleRate);
    if (idx < 0) idx = 3; // 48000
    const aot = 2; // AAC-LC
    const ch = 2;
    asc = new Uint8Array([(aot << 3) | (idx >>> 1), ((idx & 1) << 7) | (ch << 3)]);
  }
  const dsi = esdsDescriptor(0x05, asc);
  const dcd = esdsDescriptor(
    0x04,
    concatBytes([
      new Uint8Array([0x40, 0x15, 0, 0, 0]),
      u32BE(192000),
      u32BE(192000),
      dsi,
    ]),
  );
  const sl = esdsDescriptor(0x06, new Uint8Array([0x02]));
  const es = esdsDescriptor(0x03, concatBytes([u16BE(2), new Uint8Array([0]), dcd, sl]));
  return mp4FullBox("esds", 0, 0, es);
}

function buildRunLengthStts(deltas) {
  const entries = [];
  for (let i = 0; i < deltas.length; i++) {
    const d = Math.max(1, Math.round(deltas[i]));
    if (entries.length > 0 && entries[entries.length - 1][1] === d) {
      entries[entries.length - 1][0]++;
    } else {
      entries.push([1, d]);
    }
  }
  const parts = [u32BE(entries.length)];
  for (const [count, delta] of entries) parts.push(u32BE(count), u32BE(delta));
  return mp4FullBox("stts", 0, 0, ...parts);
}

function createMp4Muxer({ width, height, fps, codec, sampleRate = 48000 }) {
  const vTimescale = 90000;
  const aTimescale = sampleRate;
  const videoChunks = []; // { data, offset, duration, isKey }
  const audioChunks = []; // { data, offset, duration }
  let mdatSize = 0;
  let videoDesc = null;
  let audioDesc = null;

  const sampleEntryName =
    codec === "H265" ? "hvc1" : codec === "Av1" ? "av01" : "avc1";
  const configBoxName =
    codec === "H265" ? "hvcC" : codec === "Av1" ? "av1C" : "avcC";

  return {
    addVideoSample(rawBytes, meta, durationUs, isKey) {
      let data = rawBytes;
      if (codec === "H264" || codec === "H265") {
        const conv = annexBToLengthPrefixed(rawBytes);
        data = conv.data;
        if (!videoDesc && codec === "H264" && conv.nals) {
          videoDesc = buildAvcCFromNals(conv.nals);
        }
      }
      if (meta?.decoderConfig?.description && !videoDesc) {
        videoDesc = toUint8ArrayCopy(meta.decoderConfig.description);
      }
      const delta = Math.max(1, Math.round((durationUs / 1_000_000) * vTimescale));
      videoChunks.push({ data, relOffset: mdatSize, duration: delta, isKey });
      mdatSize += data.byteLength;
    },
    addAudioSample(rawBytes, meta, durationUs) {
      if (meta?.decoderConfig?.description && !audioDesc) {
        audioDesc = toUint8ArrayCopy(meta.decoderConfig.description);
      }
      const delta = Math.max(1, Math.round((durationUs / 1_000_000) * aTimescale));
      audioChunks.push({ data: rawBytes, relOffset: mdatSize, duration: delta });
      mdatSize += rawBytes.byteLength;
    },
    finalize() {
      const hasAudio = audioChunks.length > 0;
      const vTotalDur = videoChunks.reduce((s, c) => s + c.duration, 0) || Math.round(vTimescale / fps);
      const aTotalDur = audioChunks.reduce((s, c) => s + c.duration, 0);
      const movieTimescale = 1000;
      const movieDur = Math.max(
        Math.round((vTotalDur / vTimescale) * movieTimescale),
        hasAudio ? Math.round((aTotalDur / aTimescale) * movieTimescale) : 0,
      );

      const brand = codec === "H265" ? "hvc1" : codec === "Av1" ? "av01" : "isom";
      const ftyp = mp4Box(
        "ftyp",
        ascii(brand),
        u32BE(0x200),
        ascii("isom"),
        ascii("iso2"),
        ascii(codec === "H264" ? "avc1" : brand),
        ascii("mp41"),
      );

      const buildMoov = (dataBaseOffset) => {
        const unityMatrix = concatBytes([
          u32BE(0x00010000), u32BE(0), u32BE(0),
          u32BE(0), u32BE(0x00010000), u32BE(0),
          u32BE(0), u32BE(0), u32BE(0x40000000),
        ]);

        const mvhd = mp4FullBox(
          "mvhd", 0, 0,
          u32BE(0), u32BE(0),
          u32BE(movieTimescale),
          u32BE(movieDur),
          u32BE(0x00010000),
          u16BE(0x0100),
          new Uint8Array(10),
          unityMatrix,
          new Uint8Array(24),
          u32BE(hasAudio ? 3 : 2),
        );

        const use64 = dataBaseOffset + mdatSize > 0xffffffff;
        const makeChunkOffsets = (chunks) => {
          if (use64) {
            const parts = [u32BE(chunks.length)];
            for (const c of chunks) parts.push(u64BE(dataBaseOffset + c.relOffset));
            return mp4FullBox("co64", 0, 0, ...parts);
          }
          const parts = [u32BE(chunks.length)];
          for (const c of chunks) parts.push(u32BE(dataBaseOffset + c.relOffset));
          return mp4FullBox("stco", 0, 0, ...parts);
        };

        // Video Track
        const vTkhd = mp4FullBox(
          "tkhd", 0, 3,
          u32BE(0), u32BE(0),
          u32BE(1), u32BE(0),
          u32BE(Math.round((vTotalDur / vTimescale) * movieTimescale)),
          new Uint8Array(8),
          u16BE(0), u16BE(0), u16BE(0), u16BE(0),
          unityMatrix,
          u32BE(width << 16),
          u32BE(height << 16),
        );
        const vMdhd = mp4FullBox(
          "mdhd", 0, 0,
          u32BE(0), u32BE(0),
          u32BE(vTimescale),
          u32BE(vTotalDur),
          u16BE(0x55c4), u16BE(0),
        );
        const vHdlr = mp4FullBox(
          "hdlr", 0, 0,
          u32BE(0), ascii("vide"),
          new Uint8Array(12),
          ascii("VideoHandler\0"),
        );
        const vConfigPayload = videoDesc ? [mp4Box(configBoxName, videoDesc)] : [];
        const vSampleEntry = mp4Box(
          sampleEntryName,
          new Uint8Array(6),
          u16BE(1),
          new Uint8Array(16),
          u16BE(width),
          u16BE(height),
          u32BE(0x00480000),
          u32BE(0x00480000),
          u32BE(0),
          u16BE(1),
          new Uint8Array(32),
          u16BE(0x0018),
          u16BE(0xffff),
          ...vConfigPayload,
        );
        const vStsd = mp4FullBox("stsd", 0, 0, u32BE(1), vSampleEntry);
        const vStts = buildRunLengthStts(videoChunks.map((c) => c.duration));
        const keyIndices = [];
        for (let i = 0; i < videoChunks.length; i++) {
          if (videoChunks[i].isKey || i === 0) keyIndices.push(i + 1);
        }
        const vStss = mp4FullBox(
          "stss", 0, 0,
          u32BE(keyIndices.length),
          ...keyIndices.map((idx) => u32BE(idx)),
        );
        const vStsc = mp4FullBox("stsc", 0, 0, u32BE(1), u32BE(1), u32BE(1), u32BE(1));
        const vStsz = mp4FullBox(
          "stsz", 0, 0,
          u32BE(0),
          u32BE(videoChunks.length),
          ...videoChunks.map((c) => u32BE(c.data.byteLength)),
        );
        const vStbl = mp4Box("stbl", vStsd, vStts, vStss, vStsc, vStsz, makeChunkOffsets(videoChunks));
        const vmhd = mp4FullBox("vmhd", 0, 1, u16BE(0), u16BE(0), u16BE(0), u16BE(0));
        const dref = mp4FullBox("dref", 0, 0, u32BE(1), mp4FullBox("url ", 0, 1));
        const dinf = mp4Box("dinf", dref);
        const vTrak = mp4Box("trak", vTkhd, mp4Box("mdia", vMdhd, vHdlr, mp4Box("minf", vmhd, dinf, vStbl)));

        const tracks = [vTrak];

        // Audio Track
        if (hasAudio) {
          const aTkhd = mp4FullBox(
            "tkhd", 0, 3,
            u32BE(0), u32BE(0),
            u32BE(2), u32BE(0),
            u32BE(Math.round((aTotalDur / aTimescale) * movieTimescale)),
            new Uint8Array(8),
            u16BE(0), u16BE(0), u16BE(0x0100), u16BE(0),
            unityMatrix,
            u32BE(0), u32BE(0),
          );
          const aMdhd = mp4FullBox(
            "mdhd", 0, 0,
            u32BE(0), u32BE(0),
            u32BE(aTimescale),
            u32BE(aTotalDur),
            u16BE(0x55c4), u16BE(0),
          );
          const aHdlr = mp4FullBox(
            "hdlr", 0, 0,
            u32BE(0), ascii("soun"),
            new Uint8Array(12),
            ascii("SoundHandler\0"),
          );
          const mp4a = mp4Box(
            "mp4a",
            new Uint8Array(6),
            u16BE(1),
            new Uint8Array(8),
            u16BE(2),
            u16BE(16),
            u32BE(0),
            u32BE(sampleRate << 16),
            buildEsdsBox(audioDesc, sampleRate),
          );
          const aStsd = mp4FullBox("stsd", 0, 0, u32BE(1), mp4a);
          const aStts = buildRunLengthStts(audioChunks.map((c) => c.duration));
          const aStsc = mp4FullBox("stsc", 0, 0, u32BE(1), u32BE(1), u32BE(1), u32BE(1));
          const aStsz = mp4FullBox(
            "stsz", 0, 0,
            u32BE(0),
            u32BE(audioChunks.length),
            ...audioChunks.map((c) => u32BE(c.data.byteLength)),
          );
          const aStbl = mp4Box("stbl", aStsd, aStts, aStsc, aStsz, makeChunkOffsets(audioChunks));
          const smhd = mp4FullBox("smhd", 0, 0, u16BE(0), u16BE(0));
          tracks.push(mp4Box("trak", aTkhd, mp4Box("mdia", aMdhd, aHdlr, mp4Box("minf", smhd, dinf, aStbl))));
        }

        return mp4Box("moov", mvhd, ...tracks);
      };

      // faststart：先估算 moov 尺寸，再确定 mdat 精确起点
      const mdatHeaderSize = mdatSize + 8 > 0xffffffff ? 16 : 8;
      let moov = buildMoov(ftyp.byteLength + mdatHeaderSize);
      const exactOffset = ftyp.byteLength + moov.byteLength + mdatHeaderSize;
      moov = buildMoov(exactOffset);

      const mdatHeader =
        mdatHeaderSize === 16
          ? concatBytes([u32BE(1), ascii("mdat"), u64BE(mdatSize + 16)])
          : concatBytes([u32BE(mdatSize + 8), ascii("mdat")]);

      const parts = [ftyp, moov, mdatHeader];
      // 按相对偏移顺序输出（保证与 add* 调用顺序一致）
      let vi = 0;
      let ai = 0;
      while (vi < videoChunks.length || ai < audioChunks.length) {
        const takeVideo =
          ai >= audioChunks.length ||
          (vi < videoChunks.length && videoChunks[vi].relOffset < audioChunks[ai].relOffset);
        if (takeVideo) parts.push(videoChunks[vi++].data);
        else parts.push(audioChunks[ai++].data);
      }
      return parts;
    },
  };
}

// ---------------------------------------------------------------------------
// 轻量零依赖 WebM (EBML/Matroska) Muxer（VP9/AV1 + Opus）
// ---------------------------------------------------------------------------

function ebmlVintSize(num) {
  let bytes = 1;
  while (bytes < 8 && num >= Math.pow(2, 7 * bytes) - 1) bytes++;
  const out = new Uint8Array(bytes);
  let v = num;
  for (let i = bytes - 1; i >= 0; i--) {
    out[i] = v & 0xff;
    v = Math.floor(v / 256);
  }
  out[0] |= 1 << (8 - bytes);
  return out;
}

function ebmlId(id) {
  if (id <= 0xff) return new Uint8Array([id]);
  if (id <= 0xffff) return new Uint8Array([(id >>> 8) & 0xff, id & 0xff]);
  if (id <= 0xffffff) return new Uint8Array([(id >>> 16) & 0xff, (id >>> 8) & 0xff, id & 0xff]);
  return u32BE(id);
}

function ebmlEl(id, payload) {
  return concatBytes([ebmlId(id), ebmlVintSize(payload.byteLength), payload]);
}

function ebmlUint(id, value) {
  let bytes = 1;
  while (bytes < 8 && value >= Math.pow(256, bytes)) bytes++;
  const data = new Uint8Array(bytes);
  let v = value;
  for (let i = bytes - 1; i >= 0; i--) {
    data[i] = v & 0xff;
    v = Math.floor(v / 256);
  }
  return ebmlEl(id, data);
}

function ebmlFloat64(id, value) {
  const b = new ArrayBuffer(8);
  new DataView(b).setFloat64(0, value, false);
  return ebmlEl(id, new Uint8Array(b));
}

function ebmlStr(id, str) {
  return ebmlEl(id, ascii(str));
}

function buildOpusHead(sampleRate = 48000, channels = 2) {
  const out = new Uint8Array(19);
  out.set(ascii("OpusHead"), 0);
  out[8] = 1; // version
  out[9] = channels;
  out[10] = 0; out[11] = 0; // pre-skip
  out[12] = sampleRate & 0xff;
  out[13] = (sampleRate >>> 8) & 0xff;
  out[14] = (sampleRate >>> 16) & 0xff;
  out[15] = (sampleRate >>> 24) & 0xff;
  return out;
}

function createWebmMuxer({ width, height, fps, codec, hasAudio = false, sampleRate = 48000 }) {
  const vCodecId = codec === "Av1" ? "V_AV1" : "V_VP9";
  const blocks = []; // { trackNum, tsMs, isKey, data }
  let maxTsMs = 0;

  return {
    addVideoSample(data, _meta, timestampUs, isKey) {
      const tsMs = Math.max(0, Math.round(timestampUs / 1000));
      if (tsMs > maxTsMs) maxTsMs = tsMs;
      blocks.push({ trackNum: 1, tsMs, isKey, data });
    },
    addAudioSample(data, _meta, timestampUs) {
      const tsMs = Math.max(0, Math.round(timestampUs / 1000));
      if (tsMs > maxTsMs) maxTsMs = tsMs;
      blocks.push({ trackNum: 2, tsMs, isKey: true, data });
    },
    finalize() {
      blocks.sort((a, b) => a.tsMs - b.tsMs || a.trackNum - b.trackNum);

      const ebmlHeader = ebmlEl(
        0x1a45dfa3,
        concatBytes([
          ebmlUint(0x4286, 1),
          ebmlUint(0x42f7, 1),
          ebmlUint(0x42f2, 4),
          ebmlUint(0x42f3, 8),
          ebmlStr(0x4282, "webm"),
          ebmlUint(0x4287, 4),
          ebmlUint(0x4285, 2),
        ]),
      );

      const durationMs = Math.max(maxTsMs + Math.round(1000 / Math.max(1, fps)), 1);
      const info = ebmlEl(
        0x1549a966,
        concatBytes([
          ebmlUint(0x2ad7b1, 1_000_000),
          ebmlFloat64(0x4489, durationMs),
          ebmlStr(0x4d80, "MapperDX"),
          ebmlStr(0x5741, "MapperDX"),
        ]),
      );

      const vTrack = ebmlEl(
        0xae,
        concatBytes([
          ebmlUint(0xd7, 1),
          ebmlUint(0x73c5, 1),
          ebmlUint(0x83, 1), // video
          ebmlStr(0x86, vCodecId),
          ebmlEl(
            0xe0,
            concatBytes([ebmlUint(0xb0, width), ebmlUint(0xba, height)]),
          ),
        ]),
      );

      const trackParts = [vTrack];
      if (hasAudio) {
        trackParts.push(
          ebmlEl(
            0xae,
            concatBytes([
              ebmlUint(0xd7, 2),
              ebmlUint(0x73c5, 2),
              ebmlUint(0x83, 2), // audio
              ebmlStr(0x86, "A_OPUS"),
              ebmlEl(0x63a2, buildOpusHead(sampleRate, 2)),
              ebmlEl(
                0xe1,
                concatBytes([ebmlFloat64(0xb5, sampleRate), ebmlUint(0x9f, 2)]),
              ),
            ]),
          ),
        );
      }
      const tracks = ebmlEl(0x1654ae6b, concatBytes(trackParts));

      // 按关键帧与 4 秒边界切分 Cluster
      const clusters = [];
      let curClusterTs = 0;
      let curParts = [];
      const flushCluster = () => {
        if (curParts.length === 0) return;
        clusters.push(
          ebmlEl(0x1f43b675, concatBytes([ebmlUint(0xe7, curClusterTs), ...curParts])),
        );
        curParts = [];
      };

      for (const b of blocks) {
        const startNew =
          curParts.length === 0 ||
          (b.trackNum === 1 && b.isKey && b.tsMs - curClusterTs >= 2000) ||
          b.tsMs - curClusterTs >= 5000;
        if (startNew) {
          flushCluster();
          curClusterTs = b.tsMs;
        }
        const rel = Math.max(-32768, Math.min(32767, b.tsMs - curClusterTs));
        const sbHeader = new Uint8Array([
          0x80 | b.trackNum,
          (rel >>> 8) & 0xff,
          rel & 0xff,
          b.isKey ? 0x80 : 0x00,
        ]);
        curParts.push(ebmlEl(0xa3, concatBytes([sbHeader, b.data])));
      }
      flushCluster();

      const segBody = [info, tracks, ...clusters];
      let segLen = 0;
      for (const p of segBody) segLen += p.byteLength;
      const segHeader = concatBytes([ebmlId(0x18538067), ebmlVintSize(segLen)]);
      return [ebmlHeader, segHeader, ...segBody];
    },
  };
}

// ---------------------------------------------------------------------------
// 轻量零依赖 GIF89a 编码器（6×6×6 + 32 灰度固定调色板 + Bayer 抖动 + LZW）
// ---------------------------------------------------------------------------

const BAYER4 = [
  0, 8, 2, 10,
  12, 4, 14, 6,
  3, 11, 1, 9,
  15, 7, 13, 5,
];

function buildGifPalette() {
  const pal = new Uint8Array(256 * 3);
  let idx = 0;
  for (let r = 0; r < 6; r++) {
    for (let g = 0; g < 6; g++) {
      for (let b = 0; b < 6; b++) {
        pal[idx * 3] = Math.round((r * 255) / 5);
        pal[idx * 3 + 1] = Math.round((g * 255) / 5);
        pal[idx * 3 + 2] = Math.round((b * 255) / 5);
        idx++;
      }
    }
  }
  for (let i = 0; i < 32; i++) {
    const v = Math.round((i * 255) / 31);
    pal[idx * 3] = v;
    pal[idx * 3 + 1] = v;
    pal[idx * 3 + 2] = v;
    idx++;
  }
  return pal;
}

function quantizeRgbaToGifIndices(rgba, width, height) {
  const out = new Uint8Array(width * height);
  for (let y = 0; y < height; y++) {
    const row = (y & 3) * 4;
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      const d = (BAYER4[row + (x & 3)] / 16 - 0.5) * 32;
      const r = Math.max(0, Math.min(255, rgba[i] + d));
      const g = Math.max(0, Math.min(255, rgba[i + 1] + d));
      const b = Math.max(0, Math.min(255, rgba[i + 2] + d));
      // 接近中性灰使用 32 级灰度段
      const maxC = Math.max(r, g, b);
      const minC = Math.min(r, g, b);
      if (maxC - minC < 10) {
        const gi = Math.round(((r + g + b) / 3) * 31 / 255);
        out[y * width + x] = 216 + gi;
      } else {
        const ri = Math.round((r * 5) / 255);
        const gi = Math.round((g * 5) / 255);
        const bi = Math.round((b * 5) / 255);
        out[y * width + x] = ri * 36 + gi * 6 + bi;
      }
    }
  }
  return out;
}

function lzwEncodeGif(indices, minCodeSize = 8) {
  const clearCode = 1 << minCodeSize;
  const eofCode = clearCode + 1;
  let codeSize = minCodeSize + 1;
  let nextCode = eofCode + 1;
  const table = new Map();

  const bytes = [];
  let bitBuf = 0;
  let bitCount = 0;
  const emit = (code) => {
    bitBuf |= code << bitCount;
    bitCount += codeSize;
    while (bitCount >= 8) {
      bytes.push(bitBuf & 0xff);
      bitBuf >>>= 8;
      bitCount -= 8;
    }
  };
  const reset = () => {
    table.clear();
    codeSize = minCodeSize + 1;
    nextCode = eofCode + 1;
  };

  emit(clearCode);
  let prefix = indices[0];
  for (let i = 1; i < indices.length; i++) {
    const k = indices[i];
    const key = (prefix << 8) | k;
    const hit = table.get(key);
    if (hit !== undefined) {
      prefix = hit;
    } else {
      emit(prefix);
      if (nextCode < 4096) {
        table.set(key, nextCode++);
        if (nextCode > 1 << codeSize && codeSize < 12) codeSize++;
      } else {
        emit(clearCode);
        reset();
      }
      prefix = k;
    }
  }
  emit(prefix);
  emit(eofCode);
  if (bitCount > 0) bytes.push(bitBuf & 0xff);

  // 分块打包为 GIF sub-blocks（每块最多 255 字节）
  const out = [minCodeSize];
  for (let off = 0; off < bytes.length; off += 255) {
    const len = Math.min(255, bytes.length - off);
    out.push(len);
    for (let j = 0; j < len; j++) out.push(bytes[off + j]);
  }
  out.push(0);
  return new Uint8Array(out);
}

// ---------------------------------------------------------------------------
// 磁盘保存（优先 File System Access API 流式写入，回退 Blob 下载）
// ---------------------------------------------------------------------------

async function saveParts(fileName, parts, mimeType) {
  const blob = new Blob(parts, { type: mimeType });
  if (typeof globalThis.showSaveFilePicker === "function") {
    try {
      const ext = fileName.includes(".") ? fileName.slice(fileName.lastIndexOf(".")) : "";
      const handle = await globalThis.showSaveFilePicker({
        suggestedName: fileName,
        types: ext
          ? [{ description: mimeType, accept: { [mimeType]: [ext] } }]
          : undefined,
      });
      const writable = await handle.createWritable();
      await writable.write(blob);
      await writable.close();
      return { saved: true, cancelled: false };
    } catch (err) {
      if (err?.name === "AbortError") {
        return { saved: false, cancelled: true };
      }
      // 其余异常回退常规下载
    }
  }
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = fileName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 2500);
  return { saved: true, cancelled: false };
}

// ---------------------------------------------------------------------------
// PV 视频帧提取辅助
// ---------------------------------------------------------------------------

async function createPvSeeker(pvBlob, outW, outH) {
  if (!pvBlob) return null;
  const video = document.createElement("video");
  const url = URL.createObjectURL(pvBlob);
  video.muted = true;
  video.playsInline = true;
  video.preload = "auto";
  video.src = url;
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("加载背景 PV 超时")), 8000);
    video.onloadeddata = () => {
      clearTimeout(timer);
      resolve();
    };
    video.onerror = () => {
      clearTimeout(timer);
      reject(new Error("背景 PV 解码失败"));
    };
  });
  const canvas = document.createElement("canvas");
  canvas.width = outW;
  canvas.height = outH;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  return {
    async grab(timeSec) {
      const target = Math.max(0, Math.min(video.duration || 0, timeSec));
      if (Math.abs(video.currentTime - target) > 0.008) {
        await new Promise((resolve) => {
          const timer = setTimeout(resolve, 600);
          const onSeek = () => {
            clearTimeout(timer);
            video.removeEventListener("seeked", onSeek);
            resolve();
          };
          video.addEventListener("seeked", onSeek);
          video.currentTime = target;
        });
      }
      const vw = video.videoWidth || outW;
      const vh = video.videoHeight || outH;
      const scale = Math.max(outW / vw, outH / vh);
      const dw = vw * scale;
      const dh = vh * scale;
      ctx.drawImage(video, (outW - dw) * 0.5, (outH - dh) * 0.5, dw, dh);
      return ctx.getImageData(0, 0, outW, outH).data;
    },
    dispose() {
      video.pause();
      video.removeAttribute("src");
      video.load();
      URL.revokeObjectURL(url);
    },
  };
}

// ---------------------------------------------------------------------------
// 主导出入口
// ---------------------------------------------------------------------------

async function chooseWebCodecsPlan(codec, accel, width, height, fps, crf) {
  const hwOrder =
    accel === "HardwareOnly"
      ? ["prefer-hardware"]
      : accel === "SoftwareOnly"
        ? ["prefer-software"]
        : ["prefer-hardware", "prefer-software"];

  // 若请求的容器是 MP4 但浏览器缺少 AAC AudioEncoder，自动回退 WebM (VP9+Opus) 避免静音
  const aacCfg = await probeAudioCandidate("mp4a.40.2", 48000, 192_000);
  const opusCfg = await probeAudioCandidate("opus", 48000, 192_000);

  const codecOrder =
    codec === "H264"
      ? ["H264", "Vp9", "Av1"]
      : codec === "H265"
        ? ["H265", "H264", "Vp9"]
        : codec === "Av1"
          ? ["Av1", "Vp9", "H264"]
          : ["Vp9", "H264"];

  // 先找音视频完全匹配的计划
  for (const ck of codecOrder) {
    const isMp4 = ck !== "Vp9";
    const audioCfg = isMp4 ? aacCfg : opusCfg;
    if (!audioCfg) continue;
    const bitrate = recommendedBitrateBps(width, height, fps, crf, ck);
    for (const hw of hwOrder) {
      const v = await probeVideoCandidate(ck, width, height, fps, bitrate, hw);
      if (v) {
        return {
          codec: ck,
          container: isMp4 ? "mp4" : "webm",
          videoConfig: v.config,
          codecString: v.codecString,
          audioConfig: audioCfg,
          isHardware: hw === "prefer-hardware",
        };
      }
    }
  }
  // 退而求其次：至少找到可用视频编码器（可无音频）
  for (const ck of codecOrder) {
    const isMp4 = ck !== "Vp9";
    const bitrate = recommendedBitrateBps(width, height, fps, crf, ck);
    for (const hw of hwOrder) {
      const v = await probeVideoCandidate(ck, width, height, fps, bitrate, hw);
      if (v) {
        return {
          codec: ck,
          container: isMp4 ? "mp4" : "webm",
          videoConfig: v.config,
          codecString: v.codecString,
          audioConfig: isMp4 ? aacCfg : opusCfg,
          isHardware: hw === "prefer-hardware",
        };
      }
    }
  }
  return null;
}

async function waitForEncoderQueue(encoder, maxQueue = 8) {
  while (encoder.encodeQueueSize > maxQueue) {
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, 16);
      const onDequeue = () => {
        clearTimeout(timer);
        encoder.removeEventListener("dequeue", onDequeue);
        resolve();
      };
      encoder.addEventListener("dequeue", onDequeue);
    });
  }
}

async function createFrameRenderer(glue, width, height) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  try {
    const exporter = await glue.WebVideoExporter.create_gpu(canvas, width, height);
    return { exporter, canvas, isGpu: true };
  } catch (err) {
    console.warn("[MapperDX Web Export] GPU 离屏初始化失败，回退 CPU 渲染:", err);
    const exporter = glue.WebVideoExporter.create_cpu(width, height);
    return { exporter, canvas, isGpu: false };
  }
}

function makeSafeBaseName(title) {
  const clean = (title || "mapperdx_export").trim().replace(/[\\/:*?"<>|]/g, "_");
  return clean || "mapperdx_export";
}

export async function exportWebChartVideo({
  glue,
  exportCfg,
  title,
  bgmBuffer,
  sfxEvents,
  sfxBuffers,
  sfxNormGains,
  pvBlob,
  startSec,
  endSec,
  isCancelled,
  onProgress,
}) {
  const t0 = performance.now();
  const fps = Math.max(15, Math.min(120, Math.round(Number(exportCfg.fps) || 60)));
  const rawW = Math.max(256, Math.min(3840, Math.round(Number(exportCfg.width) || 1080)));
  const rawH = Math.max(256, Math.min(3840, Math.round(Number(exportCfg.height) || 1080)));
  const width = rawW & ~1;
  const height = rawH & ~1;
  const span = Math.max(0.2, endSec - startSec);
  const totalFrames = Math.max(1, Math.ceil(span * fps));
  const frameDurationUs = Math.round(1_000_000 / fps);
  const baseName = makeSafeBaseName(title);

  // 1. GIF 分支（纯 JS GIF89a，全浏览器兼容）
  if (exportCfg.codec === "Gif") {
    const gifScale = Math.min(1, 640 / Math.max(width, height));
    const gw = Math.max(160, Math.round(width * gifScale)) & ~1;
    const gh = Math.max(160, Math.round(height * gifScale)) & ~1;
    const gifFps = Math.min(fps, 30);
    const gifFrames = Math.max(1, Math.ceil(span * gifFps));
    const delayCs = Math.max(2, Math.round(100 / gifFps));

    const { exporter, canvas, isGpu } = await createFrameRenderer(glue, gw, gh);
    const readCanvas = document.createElement("canvas");
    readCanvas.width = gw;
    readCanvas.height = gh;
    const readCtx = readCanvas.getContext("2d", { willReadFrequently: true });

    const palette = buildGifPalette();
    const parts = [
      ascii("GIF89a"),
      new Uint8Array([gw & 0xff, (gw >>> 8) & 0xff, gh & 0xff, (gh >>> 8) & 0xff, 0xf7, 0, 0]),
      palette,
      // NETSCAPE2.0 无限循环
      new Uint8Array([0x21, 0xff, 0x0b]),
      ascii("NETSCAPE2.0"),
      new Uint8Array([0x03, 0x01, 0x00, 0x00, 0x00]),
    ];

    try {
      for (let f = 0; f < gifFrames; f++) {
        if (isCancelled()) throw new Error("导出已取消");
        const t = startSec + f / gifFps;
        let rgba;
        if (isGpu) {
          exporter.render_frame(t);
          readCtx.drawImage(canvas, 0, 0);
          rgba = readCtx.getImageData(0, 0, gw, gh).data;
        } else {
          rgba = exporter.render_frame_rgba(t);
        }
        const indices = quantizeRgbaToGifIndices(rgba, gw, gh);
        parts.push(
          new Uint8Array([0x21, 0xf9, 0x04, 0x04, delayCs & 0xff, (delayCs >>> 8) & 0xff, 0, 0]),
          new Uint8Array([0x2c, 0, 0, 0, 0, gw & 0xff, (gw >>> 8) & 0xff, gh & 0xff, (gh >>> 8) & 0xff, 0]),
          lzwEncodeGif(indices, 8),
        );
        if (f === 0 || (f + 1) % 5 === 0 || f + 1 === gifFrames) {
          const elapsed = Math.max(0.001, (performance.now() - t0) / 1000);
          onProgress({
            state: "running",
            rendered: f + 1,
            total: gifFrames,
            fps: (f + 1) / elapsed,
            stage: "正在编码 GIF 动图...",
            encoder: "GIF89a [Web]",
          });
          await new Promise((r) => setTimeout(r, 0));
        }
      }
      parts.push(new Uint8Array([0x3b]));
    } finally {
      exporter.free();
    }
    const fileName = `${baseName}.gif`;
    const saveRes = await saveParts(fileName, parts, "image/gif");
    if (saveRes.cancelled) return { cancelled: true };
    return {
      outputPath: fileName,
      elapsedSec: (performance.now() - t0) / 1000,
      encoder: "GIF89a [Web]",
      hw: false,
    };
  }

  // 2. WebCodecs 高速确定性管线（首选）
  if (hasWebCodecsApi()) {
    const plan = await chooseWebCodecsPlan(exportCfg.codec, exportCfg.accel, width, height, fps, exportCfg.crf);
    if (plan) {
      const sampleRate = 48000;
      onProgress({
        state: "running",
        rendered: 0,
        total: totalFrames,
        fps: 0,
        stage: "正在离线混音 BGM 与打击音...",
        encoder: `${plan.codecString} [${plan.isHardware ? "HW" : "SW"}]`,
      });

      let mixedAudio = null;
      if (plan.audioConfig) {
        mixedAudio = await mixOfflineAudioBuffer({
          bgmBuffer,
          sfxEvents,
          sfxBuffers,
          sfxNormGains,
          startSec,
          endSec,
          bgmVolume: Number(exportCfg.bgm_volume ?? 0.85),
          sfxVolume: Number(exportCfg.sfx_volume ?? 0.75),
          sampleRate,
        });
      }

      const muxer =
        plan.container === "mp4"
          ? createMp4Muxer({ width, height, fps, codec: plan.codec, sampleRate })
          : createWebmMuxer({
              width,
              height,
              fps,
              codec: plan.codec,
              hasAudio: Boolean(mixedAudio && plan.audioConfig),
              sampleRate,
            });

      let encodeError = null;
      const videoEncoder = new VideoEncoder({
        output: (chunk, meta) => {
          const data = new Uint8Array(chunk.byteLength);
          chunk.copyTo(data);
          if (plan.container === "mp4") {
            muxer.addVideoSample(data, meta, chunk.duration || frameDurationUs, chunk.type === "key");
          } else {
            muxer.addVideoSample(data, meta, chunk.timestamp, chunk.type === "key");
          }
        },
        error: (err) => {
          encodeError = err;
        },
      });
      videoEncoder.configure(plan.videoConfig);

      let audioEncoder = null;
      if (mixedAudio && plan.audioConfig) {
        audioEncoder = new AudioEncoder({
          output: (chunk, meta) => {
            const data = new Uint8Array(chunk.byteLength);
            chunk.copyTo(data);
            if (plan.container === "mp4") {
              muxer.addAudioSample(data, meta, chunk.duration || 20000);
            } else {
              muxer.addAudioSample(data, meta, chunk.timestamp);
            }
          },
          error: (err) => {
            encodeError = err;
          },
        });
        audioEncoder.configure(plan.audioConfig);
      }

      const { exporter, canvas, isGpu } = await createFrameRenderer(glue, width, height);
      let pvSeeker = null;
      const pvScale = Math.min(1, 1280 / Math.max(width, height));
      const pvW = Math.max(256, Math.round(width * pvScale)) & ~1;
      const pvH = Math.max(256, Math.round(height * pvScale)) & ~1;
      if (pvBlob && isGpu) {
        try {
          pvSeeker = await createPvSeeker(pvBlob, pvW, pvH);
        } catch (err) {
          console.warn("[MapperDX Web Export] 背景 PV 加载失败:", err);
        }
      }

      const encoderLabel = `${plan.codecString} [${plan.isHardware ? "WebCodecs HW" : "WebCodecs SW"}${isGpu ? " · GPU" : " · CPU"}]`;
      try {
        // 先编码音频块，再逐帧编码视频
        if (audioEncoder && mixedAudio) {
          const ch0 = mixedAudio.getChannelData(0);
          const ch1 = mixedAudio.numberOfChannels > 1 ? mixedAudio.getChannelData(1) : ch0;
          const totalSamples = mixedAudio.length;
          const block = 4096;
          for (let pos = 0; pos < totalSamples; pos += block) {
            if (isCancelled()) throw new Error("导出已取消");
            if (encodeError) throw encodeError;
            const n = Math.min(block, totalSamples - pos);
            const planar = new Float32Array(n * 2);
            planar.set(ch0.subarray(pos, pos + n), 0);
            planar.set(ch1.subarray(pos, pos + n), n);
            const ad = new AudioData({
              format: "f32-planar",
              sampleRate,
              numberOfFrames: n,
              numberOfChannels: 2,
              timestamp: Math.round((pos / sampleRate) * 1_000_000),
              data: planar,
            });
            audioEncoder.encode(ad);
            ad.close();
            if (audioEncoder.encodeQueueSize > 16) {
              await waitForEncoderQueue(audioEncoder, 8);
            }
          }
          await audioEncoder.flush();
          audioEncoder.close();
          audioEncoder = null;
        }

        const keyInterval = Math.max(30, fps * 2);
        for (let f = 0; f < totalFrames; f++) {
          if (isCancelled()) throw new Error("导出已取消");
          if (encodeError) throw encodeError;
          const t = startSec + f / fps;
          if (pvSeeker) {
            const pvRgba = await pvSeeker.grab(t);
            exporter.set_background_rgba(pvW, pvH, pvRgba);
          }

          const timestampUs = Math.round((f / fps) * 1_000_000);
          let frame;
          if (isGpu) {
            exporter.render_frame(t);
            frame = new VideoFrame(canvas, {
              timestamp: timestampUs,
              duration: frameDurationUs,
            });
          } else {
            const rgba = exporter.render_frame_rgba(t);
            frame = new VideoFrame(rgba, {
              format: "RGBA",
              codedWidth: width,
              codedHeight: height,
              timestamp: timestampUs,
              duration: frameDurationUs,
            });
          }
          videoEncoder.encode(frame, { keyFrame: f % keyInterval === 0 });
          frame.close();

          if (videoEncoder.encodeQueueSize > 8) {
            await waitForEncoderQueue(videoEncoder, 4);
          }
          if (f === 0 || (f + 1) % 8 === 0 || f + 1 === totalFrames) {
            const elapsed = Math.max(0.001, (performance.now() - t0) / 1000);
            onProgress({
              state: "running",
              rendered: f + 1,
              total: totalFrames,
              fps: (f + 1) / elapsed,
              stage: "正在渲染并编码视频帧...",
              encoder: encoderLabel,
            });
            await new Promise((r) => setTimeout(r, 0));
          }
        }

        await videoEncoder.flush();
        if (encodeError) throw encodeError;
      } finally {
        try {
          if (videoEncoder.state !== "closed") videoEncoder.close();
        } catch { /* ignore */ }
        try {
          if (audioEncoder && audioEncoder.state !== "closed") audioEncoder.close();
        } catch { /* ignore */ }
        pvSeeker?.dispose();
        exporter.free();
      }

      const parts = muxer.finalize();
      const mimeType = plan.container === "mp4" ? "video/mp4" : "video/webm";
      const fileName = `${baseName}.${plan.container}`;
      const saveRes = await saveParts(fileName, parts, mimeType);
      if (saveRes.cancelled) return { cancelled: true };
      return {
        outputPath: fileName,
        elapsedSec: (performance.now() - t0) / 1000,
        encoder: encoderLabel,
        hw: plan.isHardware,
      };
    }
  }

  // 3. MediaRecorder 实时录制兼容回退（老浏览器 / WebView）
  if (typeof globalThis.MediaRecorder !== "function") {
    throw new Error("当前浏览器不支持 WebCodecs 或 MediaRecorder 视频编码，请改用 GIF 或桌面端导出");
  }
  const chosen = MEDIA_RECORDER_CANDIDATES.find((c) => {
    try {
      return MediaRecorder.isTypeSupported(c.mime);
    } catch {
      return false;
    }
  });
  if (!chosen) {
    throw new Error("当前浏览器未提供可用的 MediaRecorder 视频格式");
  }

  const { exporter, canvas, isGpu } = await createFrameRenderer(glue, width, height);
  const drawCanvas = isGpu ? canvas : document.createElement("canvas");
  if (!isGpu) {
    drawCanvas.width = width;
    drawCanvas.height = height;
  }
  const drawCtx = isGpu ? null : drawCanvas.getContext("2d");
  const stream = drawCanvas.captureStream(fps);

  const mixedAudio = await mixOfflineAudioBuffer({
    bgmBuffer,
    sfxEvents,
    sfxBuffers,
    sfxNormGains,
    startSec,
    endSec,
    bgmVolume: Number(exportCfg.bgm_volume ?? 0.85),
    sfxVolume: Number(exportCfg.sfx_volume ?? 0.75),
    sampleRate: 48000,
  });
  const liveAudioCtx = new AudioContext();
  const dest = liveAudioCtx.createMediaStreamDestination();
  const audioSrc = liveAudioCtx.createBufferSource();
  audioSrc.buffer = mixedAudio;
  audioSrc.connect(dest);
  for (const track of dest.stream.getAudioTracks()) stream.addTrack(track);

  const chunks = [];
  const recorder = new MediaRecorder(stream, {
    mimeType: chosen.mime,
    videoBitsPerSecond: recommendedBitrateBps(width, height, fps, exportCfg.crf, chosen.codec),
  });
  const donePromise = new Promise((resolve, reject) => {
    recorder.ondataavailable = (ev) => {
      if (ev.data && ev.data.size > 0) chunks.push(ev.data);
    };
    recorder.onerror = (ev) => reject(ev.error || new Error("MediaRecorder 录制失败"));
    recorder.onstop = () => resolve();
  });

  try {
    recorder.start(250);
    audioSrc.start();
    const recStart = performance.now();
    let lastFrame = -1;
    while (true) {
      if (isCancelled()) throw new Error("导出已取消");
      const elapsedSec = (performance.now() - recStart) / 1000;
      const t = startSec + elapsedSec;
      const frameIdx = Math.min(totalFrames, Math.floor(elapsedSec * fps));
      if (frameIdx !== lastFrame) {
        lastFrame = frameIdx;
        if (isGpu) {
          exporter.render_frame(Math.min(endSec, t));
        } else {
          const rgba = exporter.render_frame_rgba(Math.min(endSec, t));
          drawCtx.putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);
        }
        if (frameIdx % 10 === 0 || frameIdx >= totalFrames) {
          onProgress({
            state: "running",
            rendered: frameIdx,
            total: totalFrames,
            fps: frameIdx / Math.max(0.001, elapsedSec),
            stage: "正在录制兼容视频...",
            encoder: chosen.label,
          });
        }
      }
      if (elapsedSec >= span) break;
      await new Promise((r) => requestAnimationFrame(r));
    }
  } finally {
    try { audioSrc.stop(); } catch { /* ignore */ }
    try { if (recorder.state !== "inactive") recorder.stop(); } catch { /* ignore */ }
    await donePromise.catch(() => {});
    await liveAudioCtx.close().catch(() => {});
    exporter.free();
  }

  const fileName = `${baseName}.${chosen.ext}`;
  const saveRes = await saveParts(fileName, chunks, chosen.mime);
  if (saveRes.cancelled) return { cancelled: true };
  return {
    outputPath: fileName,
    elapsedSec: (performance.now() - t0) / 1000,
    encoder: chosen.label,
    hw: false,
  };
}
