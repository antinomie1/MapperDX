use std::f32::consts::TAU;

use mapperdx_audio::{
    AudioTrack, SfxBank, build_sfx_events, compute_waveform, decode_audio_file, mix_offline_pcm,
    write_wav_stereo_16,
};
use mapperdx_simai::{ParseOptions, parse_chart};

#[test]
fn synthesize_mix_wav_and_waveform() {
    let sr = 44_100u32;
    let mut samples = Vec::with_capacity(sr as usize * 2);
    for i in 0..sr as usize {
        let s = (TAU * 440.0 * (i as f32 / sr as f32)).sin() * 0.25;
        samples.push(s);
        samples.push(s);
    }
    let bgm = AudioTrack {
        sample_rate: sr,
        samples,
    };

    let parsed = parse_chart("(120){4}\n1,2b,3x,C1f,\nE\n", ParseOptions::default());
    let events = build_sfx_events(&parsed.chart);
    assert!(events.len() >= 4);

    let bank = SfxBank::default();
    assert!(bank.loaded_count() >= 7, "应加载 assets/SFX 中的真实街机打击音 WAV");
    let mixed = mix_offline_pcm(Some(&bgm), &events, &bank, 0.0, 2.0, 0.7, 0.8);
    assert_eq!(mixed.frame_count(), (sr * 2) as usize);

    let tmp = std::env::temp_dir().join("mapperdx_audio_test.wav");
    write_wav_stereo_16(&tmp, &mixed).expect("应能写出 WAV");
    let decoded = decode_audio_file(&tmp).expect("symphonia 应能解码 WAV");
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(decoded.sample_rate, sr);
    assert_eq!(decoded.frame_count(), mixed.frame_count());

    let wf = compute_waveform(&bgm, 250.0);
    assert!(wf.peaks.len() >= 250);
    let (mn, mx, rms) = wf.sample_range(0.1, 0.5);
    assert!(mn < -0.2 && mx > 0.2 && rms > 0.1);
}
