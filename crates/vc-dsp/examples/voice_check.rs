//! Prints the single-voice check (used to accept imported references) for WAV files:
//! `cargo run -p vc-dsp --example voice_check <file.wav>…`.

fn read_wav(path: &str) -> (Vec<f32>, u32) {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    let ch = usize::from(spec.channels.max(1));
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.unwrap() as f32 / full).collect()
        }
    };
    (raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect(), spec.sample_rate)
}

fn main() {
    for path in std::env::args().skip(1) {
        let (x, sr) = read_wav(&path);
        let frames = vc_dsp::track::track(&x, sr);
        let c = vc_dsp::track::voice_check(&x, sr, &frames);
        println!("{} {c:?} voice={}", path.rsplit('/').next().unwrap_or(&path), c.is_voice());
    }
}
