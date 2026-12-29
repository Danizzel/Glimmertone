//! Pipelines, deren Shader sich in der Entwicklung live neu laden.

use std::{
    panic::resume_unwind,
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::SystemTime,
};

use crate::Gpu;

/// Shader-Datei aus `src/shaders`. Der Text ist fest eingebaut.
#[derive(Clone, Copy)]
pub(crate) struct ShaderFile {
    pub name: &'static str,
    pub embedded: &'static str,
}

macro_rules! shader_file {
    ($name:literal) => {
        $crate::shader::ShaderFile {
            name: $name,
            embedded: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/shaders/", $name)),
        }
    };
}
pub(crate) use shader_file;

impl ShaderFile {
    fn path(self) -> PathBuf {
        [env!("CARGO_MANIFEST_DIR"), "src", "shaders", self.name].iter().collect()
    }

    /// Nur in der Entwicklung. Auf anderen PCs gibt es die Dateien nicht.
    fn modified(self) -> Option<SystemTime> {
        if !cfg!(debug_assertions) {
            return None;
        }
        std::fs::metadata(self.path()).ok()?.modified().ok()
    }
}

/// Beschreibung einer Pipeline. Einstiegspunkte sind `vs_…` und `fs_…` der Datei.
pub(crate) struct PipelineSpec {
    pub file: ShaderFile,
    /// Wird vor die Datei gesetzt, etwa gemeinsame Funktionen und die Parameter des Modus.
    pub prelude: String,
    pub vertex: &'static str,
    pub fragment: &'static str,
    pub format: wgpu::TextureFormat,
    pub blend: Option<wgpu::BlendState>,
    pub topology: wgpu::PrimitiveTopology,
    pub layouts: Vec<wgpu::BindGroupLayout>,
}

/// Rechnung auf der Grafikkarte, Einstiegspunkt ist `cs_…`.
pub(crate) struct ComputeSpec {
    pub file: ShaderFile,
    pub prelude: String,
    pub entry: &'static str,
    pub layouts: Vec<wgpu::BindGroupLayout>,
}

pub(crate) trait Spec: Send + Sync + 'static {
    type Built: Send + Sync + 'static;
    fn file(&self) -> ShaderFile;
    fn build(&self, device: &wgpu::Device, source: &str) -> Result<Self::Built, String>;
}

impl Spec for PipelineSpec {
    type Built = wgpu::RenderPipeline;

    fn file(&self) -> ShaderFile {
        self.file
    }

    fn build(&self, device: &wgpu::Device, source: &str) -> Result<Self::Built, String> {
        build(device, self, source)
    }
}

impl Spec for ComputeSpec {
    type Built = wgpu::ComputePipeline;

    fn file(&self) -> ShaderFile {
        self.file
    }

    fn build(&self, device: &wgpu::Device, source: &str) -> Result<Self::Built, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (module, layout) = parts(device, self.file, &self.prelude, source, &self.layouts);
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(self.file.name),
            layout: Some(&layout),
            module: &module,
            entry_point: Some(self.entry),
            compilation_options: Default::default(),
            cache: None,
        });
        pollster::block_on(scope.pop()).map_or(Ok(pipeline), |error| Err(error.to_string()))
    }
}

/// Entsteht in einem eigenen Thread. Wer es braucht, wartet so lange.
type Building<T> = LazyLock<T, Box<dyn FnOnce() -> T + Send>>;

fn building<T>(finish: impl FnOnce() -> T + Send + 'static) -> Building<T> {
    LazyLock::new(Box::new(finish))
}

/// Pipeline, die sich neu bauen kann.
pub(crate) struct Live<S: Spec> {
    spec: Arc<S>,
    pipeline: Building<S::Built>,
    modified: Option<SystemTime>,
    error: Option<String>,
}

pub(crate) type Pipeline = Live<PipelineSpec>;
pub(crate) type Compute = Live<ComputeSpec>;

impl<S: Spec> Live<S> {
    /// Das Übersetzen dauert, vor allem mit DX12. Darum laufen alle Pipelines zugleich, jede in ihrem Thread. Wer welche anlegt, wartet am
    /// Ende einmal auf alle ([`Reload::refresh`]), sonst stockt später ein Bild.
    pub fn new(gpu: &Gpu, spec: S) -> Self {
        let (file, spec) = (spec.file(), Arc::new(spec));
        let modified = file.modified();
        let (device, plan) = (gpu.device.clone(), spec.clone());
        let thread = std::thread::spawn(move || {
            plan.build(&device, file.embedded)
                .unwrap_or_else(|e| panic!("Eingebauter Shader {} ist fehlerhaft: {e}", file.name))
        });
        let pipeline = building(|| thread.join().unwrap_or_else(|panic| resume_unwind(panic)));
        Self { spec, pipeline, modified, error: None }
    }

    pub fn get(&self) -> &S::Built {
        &self.pipeline
    }
}

pub(crate) trait Reload {
    /// Wartet, bis die Pipeline fertig ist, und lädt die Datei neu, wenn sie sich geändert hat. Bei einem Fehler läuft der alte Shader
    /// weiter.
    fn refresh(&mut self, gpu: &Gpu);
    fn error(&self) -> Option<&str>;
}

impl<S: Spec> Reload for Live<S> {
    fn refresh(&mut self, gpu: &Gpu) {
        LazyLock::force(&self.pipeline);
        let file = self.spec.file();
        let modified = file.modified();
        if modified.is_none() || modified == self.modified {
            return;
        }
        self.modified = modified;
        let Ok(source) = std::fs::read_to_string(file.path()) else { return };
        match self.spec.build(&gpu.device, &source) {
            Ok(pipeline) => (self.pipeline, self.error) = (building(|| pipeline), None),
            Err(error) => self.error = Some(format!("{}: {error}", file.name)),
        }
    }

    fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

fn parts(
    device: &wgpu::Device,
    file: ShaderFile,
    prelude: &str,
    source: &str,
    layouts: &[wgpu::BindGroupLayout],
) -> (wgpu::ShaderModule, wgpu::PipelineLayout) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(file.name),
        source: wgpu::ShaderSource::Wgsl(format!("{prelude}\n{source}").into()),
    });
    let layouts: Vec<_> = layouts.iter().map(Some).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(file.name),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    (module, layout)
}

fn build(device: &wgpu::Device, spec: &PipelineSpec, source: &str) -> Result<wgpu::RenderPipeline, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let (module, layout) = parts(device, spec.file, &spec.prelude, source, &spec.layouts);
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(spec.file.name),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(spec.vertex),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState { topology: spec.topology, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(spec.fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: spec.format,
                blend: spec.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    match pollster::block_on(scope.pop()) {
        None => Ok(pipeline),
        Some(error) => Err(error.to_string()),
    }
}

/// Deckt nach Alpha ab, Farben sind schon damit malgenommen.
pub(crate) const OVER: wgpu::BlendState = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;

/// Addiert Licht auf das vorhandene Bild.
pub(crate) const ADD: wgpu::BlendState = {
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState { color: add, alpha: add }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_shader_gives_a_message_instead_of_a_crash() {
        let gpu = Gpu::headless().expect("Grafikkarte");
        let spec = PipelineSpec {
            file: shader_file!("test_card.wgsl"),
            prelude: String::new(),
            vertex: "vs",
            fragment: "fs",
            format: wgpu::TextureFormat::Rgba16Float,
            blend: None,
            topology: wgpu::PrimitiveTopology::TriangleList,
            layouts: Vec::new(),
        };
        let good = "@vertex fn vs() -> @builtin(position) vec4f { return vec4f(0.0); }
            @fragment fn fs() -> @location(0) vec4f { return vec4f(1.0); }";
        build(&gpu.device, &spec, good).unwrap();
        for broken in
            ["das ist kein WGSL", &good.replace("fn fs", "fn anders"), &good.replace("vec4f(1.0)", "farbe")]
        {
            assert!(!build(&gpu.device, &spec, broken).unwrap_err().is_empty());
        }
    }
}
