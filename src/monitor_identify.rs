use std::fs::File;
use std::os::fd::{AsFd, FromRawFd};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gtk::cairo::{Context, FontSlant, FontWeight, Format, ImageSurface};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

static IDENTIFY_GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) struct IdentifyTarget {
    pub(crate) name: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[derive(Clone, Default)]
struct OutputInfo {
    name: Option<String>,
    mode: Option<(i32, i32)>,
    scale: i32,
    geometry: (i32, i32),
}

struct OutputEntry {
    proxy: wl_output::WlOutput,
    info: OutputInfo,
}

struct LayerEntry {
    surface: wl_surface::WlSurface,
    layer_surface: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    configured: bool,
    logical_size: (u32, u32),
    pixel_size: (u32, u32),
    scale: i32,
    name: String,
    text_origin: (f64, f64),
    font_size: f64,
}

struct BufferEntry {
    _file: File,
    mapping: *mut libc::c_void,
    len: usize,
    buffer: wl_buffer::WlBuffer,
}

#[derive(Default)]
struct IdentifyState {
    outputs: Vec<OutputEntry>,
    layers: Vec<LayerEntry>,
    buffers: Vec<BufferEntry>,
}

struct ProbeState;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ProbeState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for IdentifyState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, usize> for IdentifyState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        data: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(*data) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, .. } => {
                output.info.geometry = (x, y);
            }
            wl_output::Event::Mode {
                flags,
                width,
                height,
                ..
            } => {
                let flags = match flags {
                    WEnum::Value(flags) => flags,
                    WEnum::Unknown(_) => wl_output::Mode::empty(),
                };
                if output.info.mode.is_none()
                    || flags.contains(wl_output::Mode::Current)
                    || flags.contains(wl_output::Mode::Preferred)
                {
                    output.info.mode = Some((width, height));
                }
            }
            wl_output::Event::Scale { factor } => {
                output.info.scale = factor.max(1);
            }
            wl_output::Event::Name { name } => {
                output.info.name = Some(name);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, usize> for IdentifyState {
    fn event(
        state: &mut Self,
        layer_surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        data: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer_surface.ack_configure(serial);
                if let Some(layer) = state.layers.get_mut(*data) {
                    layer.configured = true;
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {}
            _ => {}
        }
    }
}

delegate_noop!(IdentifyState: ignore wl_compositor::WlCompositor);
delegate_noop!(IdentifyState: ignore wl_shm::WlShm);
delegate_noop!(IdentifyState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(IdentifyState: ignore wl_buffer::WlBuffer);
delegate_noop!(IdentifyState: ignore wl_surface::WlSurface);
delegate_noop!(IdentifyState: ignore wl_region::WlRegion);
delegate_noop!(IdentifyState: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

fn configured_target(
    targets: &[IdentifyTarget],
    info: &OutputInfo,
    index: usize,
) -> Option<String> {
    let (gx, gy) = info.geometry;
    let matched = targets.iter().min_by(|a, b| {
        let da = (a.x - gx as f64).abs() + (a.y - gy as f64).abs();
        let db = (b.x - gx as f64).abs() + (b.y - gy as f64).abs();
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(target) = matched {
        let distance = (target.x - gx as f64).abs() + (target.y - gy as f64).abs();
        if distance <= 2.0 && !target.name.trim().is_empty() {
            return Some(target.name.trim().to_string());
        }
    }
    targets
        .get(index)
        .map(|target| target.name.trim().to_string())
        .filter(|name| !name.is_empty())
}

pub(crate) struct IdentifyTextLayout {
    pub(crate) logical_size: (u32, u32),
    pub(crate) pixel_size: (u32, u32),
    pub(crate) scale: i32,
    pub(crate) font_size: f64,
    pub(crate) origin: (f64, f64),
}

fn measure(name: &str, font_size: f64) -> (f64, f64, f64, f64) {
    let Ok(surface) = ImageSurface::create(Format::ARgb32, 1, 1) else {
        return (font_size, font_size, 0.0, 0.0);
    };
    let Ok(context) = Context::new(&surface) else {
        return (font_size, font_size, 0.0, 0.0);
    };
    context.select_font_face("Sans", FontSlant::Normal, FontWeight::Bold);
    context.set_font_size(font_size);
    match context.text_extents(name) {
        Ok(extents) => (
            extents.width(),
            extents.height(),
            extents.x_bearing(),
            extents.y_bearing(),
        ),
        Err(_) => (font_size, font_size, 0.0, 0.0),
    }
}

pub(crate) fn identify_text_layout(
    name: &str,
    output_w: f64,
    output_h: f64,
    scale: i32,
) -> IdentifyTextLayout {
    let scale = scale.max(1);
    let base = (output_h * 0.09).clamp(32.0, 180.0);
    let (width, height, _, _) = measure(name, base);
    let fit = ((output_w * 0.4) / width.max(1.0))
        .min((output_h * 0.16) / height.max(1.0))
        .min(1.0);
    let font_logical = (base * fit).max(1.0);
    let (text_w, text_h, x_bearing, y_bearing) = measure(name, font_logical);
    let padding = 2.0;
    let logical_w = (text_w + padding * 2.0).ceil().max(1.0);
    let logical_h = (text_h + padding * 2.0).ceil().max(1.0);
    let pixel_w = (logical_w * scale as f64).ceil().max(1.0) as u32;
    let pixel_h = (logical_h * scale as f64).ceil().max(1.0) as u32;
    let scale_f = scale as f64;
    IdentifyTextLayout {
        logical_size: (logical_w as u32, logical_h as u32),
        pixel_size: (pixel_w, pixel_h),
        scale,
        font_size: font_logical * scale_f,
        origin: (
            (padding - x_bearing) * scale_f,
            (padding - y_bearing) * scale_f,
        ),
    }
}

pub(crate) fn layer_shell_available() -> bool {
    let Ok(connection) = Connection::connect_to_env() else {
        return false;
    };
    let Ok((globals, _queue)) = registry_queue_init::<ProbeState>(&connection) else {
        return false;
    };
    let mut compositor = false;
    let mut shm = false;
    let mut layer_shell = false;
    let mut output = false;
    for global in globals.contents().clone_list() {
        match global.interface.as_str() {
            "wl_compositor" => compositor = true,
            "wl_shm" => shm = true,
            "zwlr_layer_shell_v1" => layer_shell = true,
            "wl_output" => output = true,
            _ => {}
        }
    }
    compositor && shm && layer_shell && output
}

pub(crate) fn cancel_identify() {
    IDENTIFY_GENERATION.fetch_add(1, Ordering::SeqCst);
}

pub(crate) fn spawn_identify(targets: Vec<IdentifyTarget>) {
    let generation = IDENTIFY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        if let Err(error) = run_identify(&targets, generation) {
            eprintln!("nix-settings-gui: monitor identify failed: {error}");
        }
    });
}

fn create_buffer(
    shm: &wl_shm::WlShm,
    qh: &QueueHandle<IdentifyState>,
    layer: &LayerEntry,
) -> Result<(BufferEntry, ImageSurface), String> {
    let (pixel_w, pixel_h) = layer.pixel_size;
    let stride = pixel_w as i32 * 4;
    let size = stride as usize * pixel_h as usize;
    let fd = unsafe {
        libc::memfd_create(
            b"nsg-monitor-identify\0".as_ptr() as *const libc::c_char,
            libc::MFD_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err("memfd_create failed".to_string());
    }
    let file = unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::ftruncate(fd, size as libc::off_t) } != 0 {
        return Err("ftruncate failed".to_string());
    }
    let mapping = unsafe {
        libc::mmap(
            ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        )
    };
    if mapping == libc::MAP_FAILED {
        return Err("mmap failed".to_string());
    }
    let pool = shm.create_pool(file.as_fd(), size as i32, qh, ());
    let buffer = pool.create_buffer(
        0,
        pixel_w as i32,
        pixel_h as i32,
        stride,
        wl_shm::Format::Argb8888,
        qh,
        (),
    );
    pool.destroy();
    Ok((
        BufferEntry {
            _file: file,
            mapping,
            len: size,
            buffer,
        },
        ImageSurface::create(Format::ARgb32, pixel_w as i32, pixel_h as i32)
            .map_err(|error| error.to_string())?,
    ))
}

fn paint_text(surface: &ImageSurface, layer: &LayerEntry) -> Result<(), String> {
    let context = Context::new(surface).map_err(|error| error.to_string())?;
    context.set_operator(gtk::cairo::Operator::Source);
    context.set_source_rgba(0.0, 0.0, 0.0, 0.0);
    context.paint().map_err(|error| error.to_string())?;
    context.set_operator(gtk::cairo::Operator::Over);
    context.select_font_face("Sans", FontSlant::Normal, FontWeight::Bold);
    context.set_font_size(layer.font_size);
    context.set_source_rgba(1.0, 1.0, 1.0, 0.96);
    context.move_to(layer.text_origin.0, layer.text_origin.1);
    context.show_text(&layer.name).map_err(|error| error.to_string())?;
    surface.flush();
    Ok(())
}

fn copy_surface(data: &[u8], stride: usize, width: u32, height: u32, target: *mut u8) {
    for row in 0..height as usize {
        let source_offset = row * stride;
        let target_offset = row * width as usize * 4;
        if source_offset + width as usize * 4 > data.len() {
            break;
        }
        unsafe {
            ptr::copy_nonoverlapping(
                data[source_offset..].as_ptr(),
                target.add(target_offset),
                width as usize * 4,
            );
        }
    }
}

fn run_identify(targets: &[IdentifyTarget], generation: u64) -> Result<(), String> {
    let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let (globals, mut event_queue) =
        registry_queue_init::<IdentifyState>(&connection).map_err(|error| error.to_string())?;
    let qh = event_queue.handle();

    let compositor = globals
        .bind::<wl_compositor::WlCompositor, _, _>(&qh, 1..=4, ())
        .map_err(|error| error.to_string())?;
    let shm = globals
        .bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ())
        .map_err(|error| error.to_string())?;
    let layer_shell = globals
        .bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, _, _>(&qh, 1..=4, ())
        .map_err(|error| error.to_string())?;

    let mut state = IdentifyState::default();

    for global in globals
        .contents()
        .clone_list()
        .into_iter()
        .filter(|global| global.interface == "wl_output")
    {
        let index = state.outputs.len();
        let version = global.version.min(4);
        let proxy = globals
            .registry()
            .bind::<wl_output::WlOutput, _, _>(global.name, version, &qh, index);
        state.outputs.push(OutputEntry {
            proxy,
            info: OutputInfo::default(),
        });
    }
    event_queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;

    let anchor_bits = zwlr_layer_surface_v1::Anchor::Top
        | zwlr_layer_surface_v1::Anchor::Bottom
        | zwlr_layer_surface_v1::Anchor::Left
        | zwlr_layer_surface_v1::Anchor::Right;
    for index in 0..state.outputs.len() {
        let proxy = state.outputs[index].proxy.clone();
        let info = state.outputs[index].info.clone();
        let fallback = configured_target(targets, &info, index);
        let name = info
            .name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .or(fallback)
            .unwrap_or_else(|| format!("Monitor {}", index + 1));
        let scale = info.scale.max(1);
        let (mode_w, mode_h) = info.mode.unwrap_or((1920, 1080));
        let output_w = (mode_w as f64 / scale as f64).max(1.0);
        let output_h = (mode_h as f64 / scale as f64).max(1.0);
        let layout = identify_text_layout(&name, output_w, output_h, scale);
        let surface = compositor.create_surface(&qh, ());
        let region = compositor.create_region(&qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        let layer_index = state.layers.len();
        let layer_surface = layer_shell.get_layer_surface(
            &surface,
            Some(&proxy),
            zwlr_layer_shell_v1::Layer::Overlay,
            "nsg-monitor-identify".to_string(),
            &qh,
            layer_index,
        );
        layer_surface.set_anchor(anchor_bits);
        layer_surface.set_size(layout.logical_size.0, layout.logical_size.1);
        layer_surface.set_exclusive_zone(-1);
        layer_surface.set_keyboard_interactivity(
            zwlr_layer_surface_v1::KeyboardInteractivity::None,
        );
        layer_surface.set_margin(0, 0, 0, 0);
        state.layers.push(LayerEntry {
            surface: surface.clone(),
            layer_surface,
            configured: false,
            logical_size: layout.logical_size,
            pixel_size: layout.pixel_size,
            scale: layout.scale,
            name,
            text_origin: layout.origin,
            font_size: layout.font_size,
        });
        surface.commit();
    }

    for _ in 0..10 {
        if state.layers.iter().all(|layer| layer.configured) {
            break;
        }
        event_queue
            .roundtrip(&mut state)
            .map_err(|error| error.to_string())?;
    }

    for index in 0..state.layers.len() {
        let (buffer_entry, mut image) = {
            let layer = &state.layers[index];
            create_buffer(&shm, &qh, layer)?
        };
        paint_text(&image, &state.layers[index])?;
        let stride = image.stride() as usize;
        if let Ok(data) = image.data() {
            copy_surface(
                &data,
                stride,
                state.layers[index].pixel_size.0,
                state.layers[index].pixel_size.1,
                buffer_entry.mapping as *mut u8,
            );
        }
        let layer = &state.layers[index];
        layer.surface.set_buffer_scale(layer.scale);
        layer.surface.attach(Some(&buffer_entry.buffer), 0, 0);
        layer.surface.damage(
            0,
            0,
            layer.logical_size.0 as i32,
            layer.logical_size.1 as i32,
        );
        layer.surface.commit();
        state.buffers.push(buffer_entry);
    }
    connection.flush().map_err(|error| error.to_string())?;

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && IDENTIFY_GENERATION.load(Ordering::SeqCst) == generation {
        std::thread::sleep(Duration::from_millis(100));
    }

    for layer in &state.layers {
        layer.layer_surface.destroy();
        layer.surface.destroy();
    }
    for buffer in &state.buffers {
        buffer.buffer.destroy();
        unsafe {
            libc::munmap(buffer.mapping, buffer.len);
        }
    }
    let _ = connection.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_layout_stays_within_the_identify_limits() {
        let layout = identify_text_layout("HDMI-A-1", 1920.0, 1080.0, 1);
        assert!(layout.logical_size.0 <= 1920);
        assert!(layout.logical_size.1 <= 1080);
        assert!(layout.font_size >= 32.0);
        let width_ratio = layout.logical_size.0 as f64 / 1920.0;
        let height_ratio = layout.logical_size.1 as f64 / 1080.0;
        assert!(width_ratio <= 0.41);
        assert!(height_ratio <= 0.17);
    }

    #[test]
    fn text_layout_scales_buffer_with_output_scale() {
        let one = identify_text_layout("DP-1", 1920.0, 1080.0, 1);
        let two = identify_text_layout("DP-1", 1920.0, 1080.0, 2);
        assert_eq!(two.logical_size, one.logical_size);
        assert_eq!(two.pixel_size, (one.pixel_size.0 * 2, one.pixel_size.1 * 2));
        assert_eq!(two.scale, 2);
    }
}
