//! Runs an ONNX model on the CPU with tract (pure Rust: nothing for the user to install).

use tract_onnx::prelude::*;

pub struct Model {
    plan: std::sync::Arc<TypedRunnableModel>,
    shape: Vec<usize>,
    pub gpu: bool,
}

impl Model {
    pub fn load(onnx: &[u8], shape: &[i64]) -> anyhow::Result<Self> {
        let shape: Vec<usize> = shape.iter().map(|&d| d as usize).collect();
        let plan = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(onnx))?
            .with_input_fact(0, f32::fact(&shape).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(Self { plan, shape, gpu: false })
    }

    pub fn run(&self, data: &[f32], out: &mut Vec<f32>) -> anyhow::Result<()> {
        let input = Tensor::from_shape(&self.shape, data)?;
        let result = self.plan.run(tvec!(input.into()))?;
        let mask = result[0].to_plain_array_view::<f32>()?;
        out.clear();
        out.extend(mask.iter());
        Ok(())
    }
}
