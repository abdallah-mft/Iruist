//! Runs the person-segmentation model behind the background effects: Windows ML on
//! Windows (GPU when it can), tract on Linux (CPU, pure Rust, nothing to install).
//!
//! `Model::load(onnx, input_shape)`, `run(input, output)` and `gpu` are the same on both.

#[cfg(windows)]
mod winml;
#[cfg(windows)]
pub use winml::Model;

#[cfg(target_os = "linux")]
mod tract;
#[cfg(target_os = "linux")]
pub use self::tract::Model;

#[cfg(test)]
mod tests {
    /// The shipped model loads and gives one mask value per input pixel.
    #[test]
    fn selfie_model_runs() {
        const S: usize = 256;
        let model = super::Model::load(include_bytes!("../../models/selfie_segmentation.onnx"), &[1, S as i64, S as i64, 3]).unwrap();
        let input = vec![0.5f32; S * S * 3];
        let mut out = Vec::new();
        let t = std::time::Instant::now();
        model.run(&input, &mut out).unwrap();
        println!("mask in {:?} (gpu: {})", t.elapsed(), model.gpu);
        assert_eq!(out.len(), S * S);
        assert!(out.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}
