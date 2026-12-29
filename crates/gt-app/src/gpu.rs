use std::sync::Mutex;

/// Zugang zur Grafikkarte.
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Nur beim Messen.
    clock: Option<Clock>,
}

/// Stoppuhr auf der Grafikkarte: Wann war welcher Teil eines Bildes fertig?
struct Clock {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    readable: wgpu::Buffer,
    marks: Mutex<Vec<&'static str>>,
}

/// So viele Teile eines Bildes lassen sich messen.
const MARKS: u32 = 64;

impl Gpu {
    /// DX12 kann unter Windows am zuverlässigsten HDR, Vulkan ist der Ersatz.
    pub fn new_instance() -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN;
        wgpu::Instance::new(desc)
    }

    /// Für durchsichtige Fenster. Das kann nur DX12, und nur über DirectComposition.
    pub fn new_see_through_instance() -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        desc.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        wgpu::Instance::new(desc)
    }

    /// Wartet, bis alles Gezeichnete fertig ist. Nur für Messungen.
    pub fn wait(&self) {
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("Grafikkarte antwortet");
    }

    /// Ohne Fenster, für Bilder und Tests.
    pub fn headless() -> Result<Self, String> {
        Self::open(Self::new_instance(), None)
    }

    /// Ohne Fenster und mit Stoppuhr, auf Wunsch über eine bestimmte Schnittstelle. Der Desktop läuft über DX12, ohne Vorgabe nimmt wgpu
    /// Vulkan.
    pub fn for_measuring(backends: Option<wgpu::Backends>) -> Result<Self, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends.unwrap_or(wgpu::Backends::DX12 | wgpu::Backends::VULKAN);
        Self::open_with(wgpu::Instance::new(desc), None, true)
    }

    pub fn open(instance: wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Self, String> {
        Self::open_with(instance, surface, false)
    }

    fn open_with(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface>,
        measuring: bool,
    ) -> Result<Self, String> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            ..Default::default()
        }))
        .map_err(|e| format!("Keine passende Grafikkarte gefunden: {e}"))?;
        let stopwatch = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Glimmertone"),
            required_features: if measuring { stopwatch } else { wgpu::Features::empty() },
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| format!("Grafikkarte lässt sich nicht öffnen: {e}"))?;
        let clock = measuring.then(|| Clock::new(&device));
        Ok(Self { instance, adapter, device, queue, clock })
    }

    /// Hier endet der Teil `name` eines Bildes. Ohne Stoppuhr passiert nichts.
    pub(crate) fn mark(&self, encoder: &mut wgpu::CommandEncoder, name: &'static str) {
        let Some(clock) = &self.clock else { return };
        let mut marks = clock.marks.lock().expect("kein anderer Thread misst");
        if (marks.len() as u32) < MARKS {
            encoder.write_timestamp(&clock.queries, marks.len() as u32);
            marks.push(name);
        }
    }

    /// Wie viele Millisekunden die Grafikkarte für jeden Teil des letzten Bildes gebraucht hat.
    pub fn laps(&self) -> Vec<(&'static str, f64)> {
        let Some(clock) = &self.clock else { return Vec::new() };
        let marks = std::mem::take(&mut *clock.marks.lock().expect("kein anderer Thread misst"));
        if marks.is_empty() {
            return Vec::new();
        }
        let bytes = marks.len() as u64 * u64::from(wgpu::QUERY_SIZE);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&clock.queries, 0..marks.len() as u32, &clock.resolved, 0);
        encoder.copy_buffer_to_buffer(&clock.resolved, 0, &clock.readable, 0, bytes);
        self.queue.submit([encoder.finish()]);
        let slice = clock.readable.slice(..bytes);
        slice.map_async(wgpu::MapMode::Read, |result| result.expect("Auslesen der Zeiten"));
        self.wait();
        let ticks: Vec<u64> = {
            let mapped = slice.get_mapped_range().expect("Puffer ist eingeblendet");
            mapped.as_chunks::<8>().0.iter().map(|bytes| u64::from_le_bytes(*bytes)).collect()
        };
        clock.readable.unmap();
        let period = f64::from(self.queue.get_timestamp_period()) / 1e6;
        let parts = ticks.windows(2).map(|pair| pair[1].saturating_sub(pair[0]) as f64 * period);
        marks[1..].iter().copied().zip(parts).collect()
    }

    pub(crate) fn uniform_buffer(&self, label: &str, size: usize) -> wgpu::Buffer {
        self.buffer(label, size, wgpu::BufferUsages::UNIFORM)
    }

    pub(crate) fn buffer(&self, label: &str, size: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            // Uniforms müssen ein Vielfaches von 16 Bytes groß sein und dürfen nicht leer sein.
            size: size.next_multiple_of(16).max(16) as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub(crate) fn texture(
        &self,
        label: &str,
        [width, height]: [u32; 2],
        mips: u32,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    pub(crate) fn layout(
        &self,
        label: &str,
        entries: &[(wgpu::ShaderStages, wgpu::BindingType)],
    ) -> wgpu::BindGroupLayout {
        let entries: Vec<_> = entries
            .iter()
            .enumerate()
            .map(|(i, (visibility, ty))| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: *visibility,
                ty: *ty,
                count: None,
            })
            .collect();
        self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &entries,
        })
    }

    pub(crate) fn bind_group(
        &self,
        label: &str,
        layout: &wgpu::BindGroupLayout,
        resources: &[wgpu::BindingResource],
    ) -> wgpu::BindGroup {
        let entries: Vec<_> = resources
            .iter()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource: resource.clone() })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &entries,
        })
    }

    /// Weiche Abtastung ohne Wiederholung am Rand.
    pub(crate) fn linear_sampler(&self) -> wgpu::Sampler {
        self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weich"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        })
    }
}

impl Clock {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: u64::from(MARKS * wgpu::QUERY_SIZE),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Stoppuhr"),
                ty: wgpu::QueryType::Timestamp,
                count: MARKS,
            }),
            resolved: buffer("Zeiten", wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            readable: buffer("Zeiten zum Auslesen", wgpu::BufferUsages::MAP_READ),
            marks: Mutex::default(),
        }
    }
}

/// Kurzformen für häufige Bindungen.
pub(crate) mod bind {
    use wgpu::{BindingType, BufferBindingType, SamplerBindingType, TextureSampleType, TextureViewDimension};

    pub const UNIFORM: BindingType = BindingType::Buffer {
        ty: BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    pub const STORAGE: BindingType = BindingType::Buffer {
        ty: BufferBindingType::Storage { read_only: true },
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    /// Zum Lesen und Schreiben, nur für Rechnungen.
    pub const STORAGE_MUT: BindingType = BindingType::Buffer {
        ty: BufferBindingType::Storage { read_only: false },
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    pub const TEXTURE: BindingType = BindingType::Texture {
        sample_type: TextureSampleType::Float { filterable: true },
        view_dimension: TextureViewDimension::D2,
        multisampled: false,
    };
    pub const SAMPLER: BindingType = BindingType::Sampler(SamplerBindingType::Filtering);
}
