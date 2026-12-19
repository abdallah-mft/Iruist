//! Runs an ONNX model with Windows ML, which ships with Windows 10 1809 and
//! later: no runtime to bundle. Uses the GPU through DirectML when it can,
//! the CPU otherwise.

use windows::AI::MachineLearning::{
    LearningModel, LearningModelBinding, LearningModelDevice, LearningModelDeviceKind, LearningModelSession, TensorFloat,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::core::{HSTRING, Interface, Result};

pub struct Model {
    session: LearningModelSession,
    input: HSTRING,
    output: HSTRING,
    shape: Vec<i64>,
    pub gpu: bool,
}

impl Model {
    /// Loads the model for use on the calling thread (COM is set up for it here).
    pub fn load(onnx: &[u8], shape: &[i64]) -> Result<Self> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(onnx)?;
        writer.StoreAsync()?.join()?;
        writer.FlushAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let model = LearningModel::LoadFromStream(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
        let input = model.InputFeatures()?.GetAt(0)?.Name()?;
        let output = model.OutputFeatures()?.GetAt(0)?.Name()?;
        let on = |kind| -> Result<LearningModelSession> {
            LearningModelSession::CreateFromModelOnDevice(&model, &LearningModelDevice::Create(kind)?)
        };
        let (session, gpu) = match on(LearningModelDeviceKind::DirectXHighPerformance) {
            Ok(s) => (s, true),
            Err(e) => {
                tracing::info!("Windows ML on the GPU unavailable ({e}), using the CPU");
                (on(LearningModelDeviceKind::Cpu)?, false)
            }
        };
        Ok(Self { session, input, output, shape: shape.to_vec(), gpu })
    }

    pub fn run(&self, data: &[f32], out: &mut Vec<f32>) -> Result<()> {
        let binding = LearningModelBinding::CreateFromSession(&self.session)?;
        binding.Bind(&self.input, &TensorFloat::CreateFromArray(&windows_collections::IIterable::<i64>::from(self.shape.clone()), data)?)?;
        let res = self.session.Evaluate(&binding, &HSTRING::new())?;
        let t: TensorFloat = res.Outputs()?.Lookup(&self.output)?.cast()?;
        let v = t.GetAsVectorView()?;
        out.resize(v.Size()? as usize, 0.0);
        v.GetMany(0, out)?;
        Ok(())
    }
}
