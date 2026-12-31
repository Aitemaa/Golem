//! Pure-Rust native Linux Wayland window host (`wayrs-client`, zero C libraries).
//! Tested on CachyOS + Niri (`ServerSide` decorations, fractional scale, `poll(2)` 0% idle loop).

use std::ffi::CString;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use golem_core::storage::{default_config_path, load_or_default, save_config};
use golem_core::{InputCode, ThemeMode};
use golem_engine::PlatformSession;
use golem_ui::{DEFAULT_HEIGHT, DEFAULT_WIDTH, Fonts, UiState, render_ui};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::{Errno, read, write};
use rustix::pipe::{PipeFlags, pipe_with};
use tiny_skia::Pixmap;
use wayrs_client::protocol::{
    WlCompositor, WlKeyboard, WlPointer, WlSeat, WlShm, WlSurface, wl_keyboard, wl_pointer, wl_seat,
};
use wayrs_client::{Connection, EventCtx, IoMode};
use wayrs_protocols::cursor_shape_v1::{
    WpCursorShapeDeviceV1, WpCursorShapeManagerV1, wp_cursor_shape_device_v1,
};
use wayrs_protocols::fractional_scale_v1::{
    WpFractionalScaleManagerV1, WpFractionalScaleV1, wp_fractional_scale_v1,
};
use wayrs_protocols::viewporter::{WpViewport, WpViewporter};
use wayrs_protocols::xdg_decoration_unstable_v1::{
    ZxdgDecorationManagerV1, ZxdgToplevelDecorationV1, zxdg_toplevel_decoration_v1,
};
use wayrs_protocols::xdg_shell::{
    XdgSurface, XdgToplevel, XdgWmBase, xdg_surface, xdg_toplevel, xdg_wm_base,
};

use crate::linux_shm::ShmSwapchain;

struct WaylandApp {
    shm: WlShm,
    surface: WlSurface,
    viewport: Option<WpViewport>,
    _fractional: Option<WpFractionalScaleV1>,
    _decoration: Option<ZxdgToplevelDecorationV1>,
    cursor_shape_mgr: Option<WpCursorShapeManagerV1>,
    cursor_device: Option<WpCursorShapeDeviceV1>,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    swapchain: ShmSwapchain,
    pixmap: Option<Pixmap>,
    fonts: Fonts,
    ui: UiState,
    session: PlatformSession,
    config_path: Option<PathBuf>,
    logical_w: u32,
    logical_h: u32,
    scale_120: u32,
    pointer_x: f32,
    pointer_y: f32,
    configured: bool,
    dirty: bool,
    should_close: bool,
}

impl WaylandApp {
    fn scale(&self) -> f32 {
        (self.scale_120 as f32 / 120.0).max(1.0)
    }

    fn physical_dims(&self) -> (u32, u32) {
        let s = self.scale();
        (
            ((self.logical_w as f32) * s).round().max(1.0) as u32,
            ((self.logical_h as f32) * s).round().max(1.0) as u32,
        )
    }

    fn save_if_dirty(&mut self) {
        if self.ui.config_dirty {
            if let Some(ref path) = self.config_path {
                let _ = save_config(path, &self.ui.config);
            }
            self.ui.config_dirty = false;
        }
    }

    fn draw(&mut self, conn: &mut Connection<Self>) {
        if !self.configured {
            return;
        }
        let (pw, ph) = self.physical_dims();
        let needs_new = self
            .pixmap
            .as_ref()
            .is_none_or(|p| p.width() != pw || p.height() != ph);
        if needs_new {
            self.pixmap = Pixmap::new(pw, ph);
        }
        let scale = self.scale();
        let Some(ref mut pixmap) = self.pixmap else {
            return;
        };

        let runtime = self.session.engine.runtime_snapshot();
        render_ui(pixmap, &self.fonts, scale, &mut self.ui, &runtime);

        let Ok((buffer, dst)) = self
            .swapchain
            .acquire(conn, self.shm, pw, ph, |state, idx| {
                state.swapchain.mark_released(idx);
            })
        else {
            return;
        };

        // Convert premultiplied RGBA (`tiny-skia`) → premultiplied BGRA (`wl_shm::Format::Argb8888`).
        let src = pixmap.data();
        for (s, d) in src
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0)
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }

        if let Some(vp) = self.viewport {
            vp.set_destination(conn, self.logical_w as i32, self.logical_h as i32);
        }
        self.surface.attach(conn, Some(buffer), 0, 0);
        self.surface.damage_buffer(conn, 0, 0, pw as i32, ph as i32);
        self.surface.commit(conn);
        self.dirty = false;
    }
}

pub fn run(theme: ThemeMode) -> Result<(), String> {
    if golem_engine::linux::instance_running() {
        return Err("Golem Macro is already running".into());
    }

    let config_path = default_config_path();
    let config = config_path
        .as_deref()
        .map_or_else(golem_core::AppConfig::starter, load_or_default);

    let (wake_rx, wake_tx) =
        pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).map_err(|e| format!("pipe: {e}"))?;
    let wake_tx = Arc::new(wake_tx);
    let wake_tx_cb = Arc::clone(&wake_tx);
    let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = write(wake_tx_cb.as_fd(), &[1u8]);
    });

    let session = PlatformSession::start(config.clone(), Some(wake_fn));

    let mut conn = Connection::<WaylandApp>::connect()
        .map_err(|e| format!("Wayland connect failed (is WAYLAND_DISPLAY set?): {e}"))?;
    conn.blocking_roundtrip()
        .map_err(|e| format!("Wayland roundtrip failed: {e}"))?;

    let compositor: WlCompositor = conn
        .bind_singleton(4..=6)
        .map_err(|e| format!("wl_compositor: {e}"))?;
    let shm: WlShm = conn
        .bind_singleton(1..=1)
        .map_err(|e| format!("wl_shm: {e}"))?;
    let wm_base: XdgWmBase = conn
        .bind_singleton_with_cb(1..=6, |ctx: EventCtx<WaylandApp, XdgWmBase>| {
            if let xdg_wm_base::Event::Ping(serial) = ctx.event {
                ctx.proxy.pong(ctx.conn, serial);
            }
        })
        .map_err(|e| format!("xdg_wm_base: {e}"))?;
    let seat: Option<WlSeat> = conn.bind_singleton_with_cb(1..=9, on_seat_event).ok();
    let viewporter: Option<WpViewporter> = conn.bind_singleton(1..=1).ok();
    let frac_mgr: Option<WpFractionalScaleManagerV1> = conn.bind_singleton(1..=1).ok();
    let deco_mgr: Option<ZxdgDecorationManagerV1> = conn.bind_singleton(1..=1).ok();
    let cursor_shape_mgr: Option<WpCursorShapeManagerV1> = conn.bind_singleton(1..=1).ok();

    let surface = compositor.create_surface(&mut conn);
    let viewport = viewporter.map(|v| v.get_viewport(&mut conn, surface));
    let fractional = frac_mgr.map(|fm| {
        fm.get_fractional_scale_with_cb(
            &mut conn,
            surface,
            |ctx: EventCtx<WaylandApp, WpFractionalScaleV1>| {
                if let wp_fractional_scale_v1::Event::PreferredScale(scale_120) = ctx.event
                    && scale_120 >= 120
                    && ctx.state.scale_120 != scale_120
                {
                    ctx.state.scale_120 = scale_120;
                    ctx.state.dirty = true;
                }
            },
        )
    });

    let xdg_surface = wm_base.get_xdg_surface_with_cb(
        &mut conn,
        surface,
        |ctx: EventCtx<WaylandApp, XdgSurface>| {
            if let xdg_surface::Event::Configure(serial) = ctx.event {
                ctx.proxy.ack_configure(ctx.conn, serial);
                ctx.state.configured = true;
                ctx.state.dirty = true;
            }
        },
    );
    let toplevel =
        xdg_surface.get_toplevel_with_cb(&mut conn, |ctx: EventCtx<WaylandApp, XdgToplevel>| {
            match ctx.event {
                xdg_toplevel::Event::Configure(cfg) => {
                    if cfg.width > 0 && cfg.height > 0 {
                        ctx.state.logical_w = cfg.width as u32;
                        ctx.state.logical_h = cfg.height as u32;
                        ctx.state.dirty = true;
                    }
                }
                xdg_toplevel::Event::Close => {
                    ctx.state.should_close = true;
                }
                _ => {}
            }
        });
    toplevel.set_title(&mut conn, CString::new("Golem Macro").unwrap());
    toplevel.set_app_id(&mut conn, CString::new("golem").unwrap());
    toplevel.set_min_size(&mut conn, 780, 500);

    let decoration = deco_mgr.map(|dm| {
        let d = dm.get_toplevel_decoration_with_cb(
            &mut conn,
            toplevel,
            |_ctx: EventCtx<WaylandApp, ZxdgToplevelDecorationV1>| {},
        );
        d.set_mode(&mut conn, zxdg_toplevel_decoration_v1::Mode::ServerSide);
        d
    });

    surface.commit(&mut conn);
    let _ = seat;

    let mut state = WaylandApp {
        shm,
        surface,
        viewport,
        _fractional: fractional,
        _decoration: decoration,
        cursor_shape_mgr,
        cursor_device: None,
        pointer: None,
        keyboard: None,
        swapchain: ShmSwapchain::new(),
        pixmap: None,
        fonts: Fonts::load(),
        ui: UiState::new(config, theme),
        session,
        config_path,
        logical_w: DEFAULT_WIDTH,
        logical_h: DEFAULT_HEIGHT,
        scale_120: 120,
        pointer_x: 0.0,
        pointer_y: 0.0,
        configured: false,
        dirty: true,
        should_close: false,
    };

    let quit_flag = state.session.engine.quit_flag();

    while !state.should_close && !quit_flag.load(Ordering::Acquire) {
        if state.ui.poll_capture(&state.session.engine) {
            state.dirty = true;
        }
        state.save_if_dirty();
        if state.dirty && state.configured {
            state.draw(&mut conn);
        }
        if let Err(err) = conn.flush(IoMode::Blocking)
            && err.kind() != std::io::ErrorKind::WouldBlock
        {
            break;
        }

        // SAFETY: `conn` outlives `pfds` within this loop iteration.
        let conn_fd = unsafe { BorrowedFd::borrow_raw(conn.as_raw_fd()) };
        let mut pfds = [
            PollFd::new(&conn_fd, PollFlags::IN),
            PollFd::new(&wake_rx, PollFlags::IN),
        ];
        match poll(&mut pfds, None) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(_) => break,
        }

        if !pfds[1].revents().is_empty() {
            let mut drain = [0u8; 64];
            let _ = read(wake_rx.as_fd(), &mut drain);
            state.dirty = true;
        }

        if !pfds[0].revents().is_empty() {
            match conn.recv_events(IoMode::NonBlocking) {
                Ok(()) => conn.dispatch_events(&mut state),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
    }

    state.save_if_dirty();
    state.session.engine.panic_stop();
    state.swapchain.destroy_all(&mut conn);
    Ok(())
}

fn on_seat_event(ctx: EventCtx<WaylandApp, WlSeat>) {
    if let wl_seat::Event::Capabilities(caps) = ctx.event {
        if caps.contains(wl_seat::Capability::Pointer) && ctx.state.pointer.is_none() {
            let ptr = ctx.proxy.get_pointer_with_cb(ctx.conn, on_pointer_event);
            if let Some(mgr) = ctx.state.cursor_shape_mgr {
                ctx.state.cursor_device = Some(mgr.get_pointer(ctx.conn, ptr));
            }
            ctx.state.pointer = Some(ptr);
        }
        if caps.contains(wl_seat::Capability::Keyboard) && ctx.state.keyboard.is_none() {
            let kb = ctx.proxy.get_keyboard_with_cb(ctx.conn, on_keyboard_event);
            ctx.state.keyboard = Some(kb);
        }
    }
}

fn on_pointer_event(ctx: EventCtx<WaylandApp, WlPointer>) {
    match ctx.event {
        wl_pointer::Event::Enter(ev) => {
            ctx.state.pointer_x = ev.surface_x.as_f64() as f32;
            ctx.state.pointer_y = ev.surface_y.as_f64() as f32;
            if let Some(dev) = ctx.state.cursor_device {
                dev.set_shape(
                    ctx.conn,
                    ev.serial,
                    wp_cursor_shape_device_v1::Shape::Default,
                );
            }
            if ctx
                .state
                .ui
                .handle_pointer_move(ctx.state.pointer_x, ctx.state.pointer_y)
            {
                ctx.state.dirty = true;
            }
        }
        wl_pointer::Event::Motion(ev) => {
            ctx.state.pointer_x = ev.surface_x.as_f64() as f32;
            ctx.state.pointer_y = ev.surface_y.as_f64() as f32;
            if ctx
                .state
                .ui
                .handle_pointer_move(ctx.state.pointer_x, ctx.state.pointer_y)
            {
                ctx.state.dirty = true;
            }
        }
        wl_pointer::Event::Button(ev) => {
            if ev.state == wl_pointer::ButtonState::Pressed
                && let Some(btn) = InputCode::from_evdev(ev.button as u16)
                && ctx.state.ui.handle_pointer_click(
                    ctx.state.pointer_x,
                    ctx.state.pointer_y,
                    btn,
                    &ctx.state.session.engine,
                )
            {
                ctx.state.dirty = true;
            }
        }
        _ => {}
    }
}

fn on_keyboard_event(ctx: EventCtx<WaylandApp, WlKeyboard>) {
    if let wl_keyboard::Event::Key(ev) = ctx.event
        && ev.state == wl_keyboard::KeyState::Pressed
        && let Some(code) = InputCode::from_evdev(ev.key as u16)
    {
        if code == InputCode::Escape
            && !ctx.state.ui.show_shortcuts
            && ctx.state.ui.capture.is_none()
        {
            ctx.state.should_close = true;
            return;
        }
        if ctx
            .state
            .ui
            .handle_window_key(code, &ctx.state.session.engine)
        {
            ctx.state.dirty = true;
        }
    }
}
