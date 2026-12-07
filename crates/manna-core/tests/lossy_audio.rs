//! Voice-memo carriers through lossy transcoding (requires `ffmpeg` on PATH).

use std::process::Command;

use manna_core::stego::dsss;
use manna_core::{derive_stego_key, pack_frame, unpack_frame, KdfProfile, RsConfig, StaticDict, DEFAULT_BPE_COUNT};

const PASS: &[u8] = b"grace-and-peace";
const SPEECH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/speech_16k.flac");

fn ffmpeg(args: &[&str]) {
    let ok = Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).status()
        .expect("lossy_audio tests need ffmpeg on PATH")
        .success();
    assert!(ok, "ffmpeg {args:?} failed");
}

fn read_raw(path: &std::path::Path) -> Vec<i16> {
    std::fs::read(path).unwrap().chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

#[test]
fn voice_memo_survives_mp3_and_aac_transcoding() {
    let dir = std::env::temp_dir().join(format!("manna-lossy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dict = StaticDict::train(manna_core::corpus::TRAINING_CORPUS, DEFAULT_BPE_COUNT).unwrap();
    let key = derive_stego_key(PASS, KdfProfile::FastTest).unwrap();
    let rate = 48_000u32; // the web app writes every audio carrier at 48 kHz

    let cover_raw = dir.join("cover.raw");
    ffmpeg(&["-i", SPEECH, "-ar", "48000", "-f", "s16le", cover_raw.to_str().unwrap()]);
    let mut pcm = read_raw(&cover_raw);
    let cap = dsss::capacity_bits(&pcm, 1, rate).unwrap() / 8;
    let mut text = manna_core::corpus::BENCH_FIXTURE_10KB;
    let frame = |t: &str| pack_frame(&dict, t.as_bytes(), PASS, &[3; 16], &[4; 12], 5, 0, 1, 0, KdfProfile::FastTest, RsConfig::STANDARD_255_223).unwrap();
    let mut payload = frame(text);
    while payload.len() > cap {
        text = &text[..text.len() * 4 / 5];
        payload = frame(text);
    }
    dsss::embed(&key, &mut pcm, 1, rate, &payload).unwrap();
    let stego_raw = dir.join("stego.raw");
    std::fs::write(&stego_raw, pcm.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>()).unwrap();

    for (codec, out) in [(["-c:a", "libmp3lame", "-b:a", "128k"], "memo.mp3"), (["-c:a", "aac", "-b:a", "96k"], "memo.m4a")] {
        let lossy = dir.join(out);
        let back = dir.join(format!("{out}.raw"));
        let mut args = vec!["-f", "s16le", "-ar", "48000", "-ac", "1", "-i", stego_raw.to_str().unwrap()];
        args.extend(codec);
        args.push(lossy.to_str().unwrap());
        ffmpeg(&args);
        ffmpeg(&["-i", lossy.to_str().unwrap(), "-ar", "48000", "-ac", "1", "-f", "s16le", back.to_str().unwrap()]);
        let received = read_raw(&back); // decoded length differs (codec padding): not trimmed
        let extracted = dsss::extract(&key, &received, 1, rate).unwrap();
        let errors = extracted.iter().zip(&payload).filter(|(a, b)| a != b).count();
        println!("[{out}] {} -> {} samples, payload {} B, {errors} byte errors before RS", pcm.len(), received.len(), payload.len());
        let decoded = unpack_frame(&dict, &extracted, PASS, KdfProfile::FastTest, RsConfig::STANDARD_255_223, &[]).unwrap();
        assert_eq!(decoded.plaintext, text.as_bytes());
    }
}
