//! FLAC encoding of take audio (decision in plan section 11: `flacenc`, 24-bit).

use flacenc::component::BitRepr;
use flacenc::error::Verify;

/// Encodes mono `f32` samples (−1…1) as 24-bit FLAC.
pub fn encode(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>, String> {
    const FULL: f32 = 8_388_607.0;
    let ints: Vec<i32> = samples.iter().map(|&s| (s.clamp(-1.0, 1.0) * FULL).round() as i32).collect();
    let config = flacenc::config::Encoder::default().into_verified().map_err(|e| format!("{e:?}"))?;
    let block = config.block_size;
    let source = flacenc::source::MemSource::from_samples(&ints, 1, 24, sample_rate as usize);
    let mut stream =
        flacenc::encode_with_fixed_block_size(&config, source, block).map_err(|e| format!("{e:?}"))?;
    // flacenc reports the short last block as the minimum block size, which makes libFLAC treat the
    // file as unseekable. In a fixed-block stream both must be the block size.
    stream.stream_info_mut().set_block_sizes(block, block).map_err(|e| format!("{e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| format!("{e:?}"))?;
    Ok(sink.as_slice().to_vec())
}
