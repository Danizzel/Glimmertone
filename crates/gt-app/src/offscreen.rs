use crate::Gpu;

/// Bild ohne Fenster, das sich auslesen lässt.
pub struct Offscreen {
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    size: [u32; 2],
    pixel_bytes: u32,
    /// Zeilen müssen auf 256 Bytes ausgerichtet sein.
    row_bytes: u32,
}

impl Offscreen {
    pub fn new(gpu: &Gpu, size: [u32; 2], format: wgpu::TextureFormat) -> Self {
        let pixel_bytes = format.block_copy_size(None).expect("Farbformat mit fester Pixelgröße");
        let row_bytes = (size[0] * pixel_bytes).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        Self {
            texture: gpu.texture("Bild ohne Fenster", size, 1, format, usage),
            buffer: gpu.buffer("Auslesen", (row_bytes * size[1]) as usize, wgpu::BufferUsages::MAP_READ),
            size,
            pixel_bytes,
            row_bytes,
        }
    }

    pub fn view(&self) -> wgpu::TextureView {
        self.texture.create_view(&Default::default())
    }

    /// Wartet auf die Grafikkarte und liefert die Pixel zeilenweise ohne Füllbytes.
    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.row_bytes),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = self.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.expect("Auslesen des Bildes"));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("Grafikkarte antwortet");
        let width = (self.size[0] * self.pixel_bytes) as usize;
        let mut pixels = Vec::with_capacity(width * self.size[1] as usize);
        {
            let mapped = slice.get_mapped_range().expect("Puffer ist eingeblendet");
            for row in mapped.chunks(self.row_bytes as usize) {
                pixels.extend_from_slice(&row[..width]);
            }
        }
        self.buffer.unmap();
        pixels
    }
}
