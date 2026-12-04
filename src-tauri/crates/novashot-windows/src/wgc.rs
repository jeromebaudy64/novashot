//! Persistent Windows Graphics Capture sessions, one triplet per `HMONITOR` — the native half.
//!
//! La politique des sessions (quelle image servir à l'appui) vit dans `live.rs`, portable,
//! éprouvée sans bureau. Ce fichier n'en sert que la moitié native, par la couture
//! `FeedSource` / `Feed` : naître le triplet Item + FramePool + Session d'un écran (`arm`),
//! remettre ses arrivées à une `Mailbox`, les convertir, et relever les faits de vie : la
//! fermeture de l'élément capturé (`GraphicsCaptureItem.Closed`) et la perte du périphérique
//! D3D (`GetDeviceRemovedReason`). Un périphérique perdu est abandonné ; l'ouverture suivante
//! en crée un neuf, sur lequel chaque écran est rouvert. Le premier armement lance le fil
//! d'arrière-plan (`start_refresher`) qui fait tourner la passe de la politique toutes les
//! `REFRESH_TICK` : les sessions muettes y sont rouvertes hors de l'appui.
//! Hot path (`grab_screen`) : 0 CreateCaptureSession / StartCapture / CreateFreeThreaded.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use novashot_core::{CaptureError, Frame, MonitorId};
use windows::core::{IInspectable, Interface, Ref};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

use crate::capture::MonitorPlacement;
use crate::live::{
    Clock, Feed, FeedSource, LiveSessions, Mailbox, SystemClock, TopologyKey, REFRESH_TICK,
};

/// Buffers of each frame pool: one held pending in the mailbox, one free for the next arrival.
const POOL_BUFFERS: i32 = 2;

/// Serial of the next session opened, so a reopening is observable.
static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

/// One arrival, kept unconverted: given back to its pool when dropped.
struct HeldFrame(Direct3D11CaptureFrame);

impl Drop for HeldFrame {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

/// One open capture session: what it holds, closed in order on drop.
pub(crate) struct WgcSession {
    gpu: Arc<Gpu>,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    token: i64,
    closed_token: i64,
    mailbox: Arc<Mailbox<HeldFrame>>,
    width: u32,
    height: u32,
    serial: u64,
}

impl Drop for WgcSession {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.token);
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        self.mailbox.discard();
        let _ = self.pool.Close();
    }
}

impl Feed for WgcSession {
    fn take(&self, deadline: Instant) -> Option<Result<Frame, CaptureError>> {
        self.mailbox
            .take(deadline)
            .map(|held| convert(&self.gpu, &held.0, self.width, self.height))
    }

    fn closed(&self) -> bool {
        self.mailbox.closed()
    }

    fn last_sign(&self) -> Instant {
        self.mailbox.last_sign()
    }
}

struct Gpu {
    device: ID3D11Device,
    context: Mutex<ID3D11DeviceContext>,
    winrt: IDirect3DDevice,
}

// D3D11 device is free-threaded; the immediate context is behind `context`.
// The WinRT `IDirect3DDevice` wrapper is a COM pointer to that same device.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

static ENGINE: OnceLock<LiveSessions<WgcSource>> = OnceLock::new();
static TOPOLOGY: Mutex<Vec<TopologyKey>> = Mutex::new(Vec::new());

/// The D3D device the sessions draw into, and its generation (one per device created).
struct Device<G = Gpu> {
    held: Option<Arc<G>>,
    generation: u64,
}

impl<G> Device<G> {
    /// Drops the device of generation `generation`, so the next opening creates a new one. A
    /// stale `generation` — another screen renewed it first — changes nothing.
    fn renew(&mut self, generation: u64) {
        if self.generation == generation {
            // Les sessions ouvertes gardent l'ancien périphérique jusqu'à leur fermeture.
            self.held = None;
            self.generation += 1;
        }
    }
}

/// Opens the WGC sessions of the screens, on a device it renews when that device is lost.
pub(crate) struct WgcSource {
    clock: Arc<dyn Clock>,
    device: Mutex<Device>,
}

impl WgcSource {
    fn device(&self) -> MutexGuard<'_, Device> {
        self.device
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The current device, created on first use and after each renewal. Created under the
    /// lock: screens reopened in parallel share the one new device.
    fn gpu(&self) -> Result<Arc<Gpu>, CaptureError> {
        let mut device = self.device();
        if let Some(gpu) = &device.held {
            return Ok(Arc::clone(gpu));
        }
        let created = Arc::new(create_gpu()?);
        device.held = Some(Arc::clone(&created));
        Ok(created)
    }
}

impl FeedSource for WgcSource {
    type Feed = WgcSession;

    fn open_feed(&self, key: TopologyKey) -> Result<WgcSession, CaptureError> {
        arm(self.gpu()?, key, &self.clock)
    }

    fn generation(&self) -> u64 {
        self.device().generation
    }

    fn device_lost(&self) -> bool {
        self.device()
            .held
            .as_ref()
            .is_some_and(|gpu| unsafe { gpu.device.GetDeviceRemovedReason() }.is_err())
    }

    fn renew_device(&self, generation: u64) {
        self.device().renew(generation);
    }
}

/// The process-wide sessions, judged on the monotonic clock.
fn engine() -> &'static LiveSessions<WgcSource> {
    ENGINE.get_or_init(|| {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        LiveSessions::new(
            WgcSource {
                clock: Arc::clone(&clock),
                device: Mutex::new(Device {
                    held: None,
                    generation: 0,
                }),
            },
            clock,
        )
    })
}

fn ensure_com() {
    thread_local! {
        static COM: () = {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        };
    }
    COM.with(|_| {});
}

fn wgc_err(err: impl std::fmt::Display) -> CaptureError {
    CaptureError(err.to_string())
}

fn create_gpu() -> Result<Gpu, CaptureError> {
    ensure_com();
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(wgc_err)?;
    }
    let device = device.ok_or_else(|| CaptureError("D3D11CreateDevice returned no device".into()))?;
    let context =
        context.ok_or_else(|| CaptureError("D3D11CreateDevice returned no context".into()))?;
    let dxgi: IDXGIDevice = device.cast().map_err(wgc_err)?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi).map_err(wgc_err)? };
    let winrt = inspectable.cast().map_err(wgc_err)?;
    Ok(Gpu {
        device,
        context: Mutex::new(context),
        winrt,
    })
}

fn hmonitor(id: u32) -> HMONITOR {
    HMONITOR(id as usize as *mut core::ffi::c_void)
}

fn topology_of(placements: &[MonitorPlacement]) -> Vec<TopologyKey> {
    placements
        .iter()
        .map(|hit| TopologyKey {
            id: hit.id.0,
            width: hit.width,
            height: hit.height,
        })
        .collect()
}

/// Starts, once per process, the thread of the background pass over the sessions: its own
/// thread, never the UI one nor a press.
fn start_refresher() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("novashot-wgc-refresh".into())
            .spawn(|| {
                ensure_com();
                loop {
                    std::thread::sleep(REFRESH_TICK);
                    engine().refresh();
                }
            });
        if let Err(err) = spawned {
            eprintln!("wgc refresh thread not started: {err}");
        }
    });
}

/// Create missing sessions, close surplus ones. No-op when id/size/count match.
pub(crate) fn arm_placements(placements: &[MonitorPlacement]) -> Result<(), CaptureError> {
    ensure_com();
    start_refresher();
    let wanted = topology_of(placements);
    {
        let current = TOPOLOGY.lock().unwrap_or_else(|err| err.into_inner());
        if *current == wanted {
            return Ok(());
        }
    }
    engine().arm(&wanted)?;
    *TOPOLOGY.lock().unwrap_or_else(|err| err.into_inner()) = wanted;
    Ok(())
}

/// Births the triplet Item + FramePool + Session of one screen and starts it — no wait.
fn arm(gpu: Arc<Gpu>, key: TopologyKey, clock: &Arc<dyn Clock>) -> Result<WgcSession, CaptureError> {
    let item = capture_item(key.id)?;
    let size = item.Size().unwrap_or(SizeInt32 {
        Width: key.width as i32,
        Height: key.height as i32,
    });
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &gpu.winrt,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        POOL_BUFFERS,
        size,
    )
    .map_err(wgc_err)?;
    let session = pool.CreateCaptureSession(&item).map_err(wgc_err)?;
    let _ = session.SetIsBorderRequired(false);
    let _ = session.SetIsCursorCaptureEnabled(false);
    let mailbox = Arc::new(Mailbox::new(Arc::clone(clock)));
    let token = pool
        .FrameArrived(&TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new({
            let mailbox = Arc::clone(&mailbox);
            move |pool: Ref<'_, Direct3D11CaptureFramePool>, _| {
                if let Some(pool) = pool.as_ref() {
                    if let Ok(frame) = pool.TryGetNextFrame() {
                        mailbox.arrive(HeldFrame(frame));
                    }
                }
                Ok(())
            }
        }))
        .map_err(wgc_err)?;
    // Le système ferme l'élément capturé (écran débranché, topologie refaite) : la session ne
    // livrera plus rien. Le gestionnaire ne fait que le noter ; l'appui suivant la rouvre.
    let closed_token = item
        .Closed(&TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new({
            let mailbox = Arc::clone(&mailbox);
            move |_: Ref<'_, GraphicsCaptureItem>, _: Ref<'_, IInspectable>| {
                mailbox.mark_closed();
                Ok(())
            }
        }))
        .map_err(wgc_err)?;
    let live = WgcSession {
        gpu,
        item,
        pool,
        session,
        token,
        closed_token,
        mailbox,
        width: key.width,
        height: key.height,
        serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
    };
    live.session.StartCapture().map_err(wgc_err)?;
    Ok(live)
}

fn capture_item(id: u32) -> Result<GraphicsCaptureItem, CaptureError> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(wgc_err)?;
    unsafe { interop.CreateForMonitor(hmonitor(id)) }.map_err(wgc_err)
}

/// Converts one arrival to RGBA8 at the monitor's physical size.
fn convert(
    gpu: &Gpu,
    frame: &Direct3D11CaptureFrame,
    width: u32,
    height: u32,
) -> Result<Frame, CaptureError> {
    let surface = frame.Surface().map_err(wgc_err)?;
    let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(wgc_err)?;
    let texture = unsafe { access.GetInterface::<ID3D11Texture2D>() }.map_err(wgc_err)?;
    texture_to_frame(gpu, &texture, width, height)
}

fn texture_to_frame(
    gpu: &Gpu,
    source: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> Result<Frame, CaptureError> {
    let mut src_desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { source.GetDesc(&mut src_desc) };
    if width == 0 || height == 0 || width > src_desc.Width || height > src_desc.Height {
        return Err(CaptureError("WGC texture smaller than monitor".into()));
    }
    let mut staging_desc = src_desc;
    staging_desc.Width = width;
    staging_desc.Height = height;
    staging_desc.BindFlags = 0;
    staging_desc.MiscFlags = 0;
    staging_desc.Usage = D3D11_USAGE_STAGING;
    staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut staging = None;
    unsafe {
        gpu.device
            .CreateTexture2D(&staging_desc, None, Some(&mut staging))
            .map_err(wgc_err)?;
    }
    let staging = staging.ok_or_else(|| CaptureError("CreateTexture2D staging failed".into()))?;
    let region = D3D11_BOX {
        left: 0,
        top: 0,
        front: 0,
        right: width,
        bottom: height,
        back: 1,
    };
    let ctx = gpu.context.lock().unwrap_or_else(|err| err.into_inner());
    let staging_res: ID3D11Resource = staging.cast().map_err(wgc_err)?;
    let source_res: ID3D11Resource = source.cast().map_err(wgc_err)?;
    unsafe {
        ctx.CopySubresourceRegion(
            &staging_res,
            0,
            0,
            0,
            0,
            &source_res,
            0,
            Some(&region),
        );
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        ctx.Map(
            &staging_res,
            0,
            D3D11_MAP_READ,
            0,
            Some(&mut mapped),
        )
        .map_err(wgc_err)?;
    }
    let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
    let src_ptr = mapped.pData as *const u8;
    let row_bytes = (width as usize) * 4;
    for row in 0..height as usize {
        let src_offset = row * mapped.RowPitch as usize;
        let dst_offset = row * row_bytes;
        unsafe {
            let src = std::slice::from_raw_parts(src_ptr.add(src_offset), row_bytes);
            bgra[dst_offset..dst_offset + row_bytes].copy_from_slice(src);
        }
    }
    unsafe { ctx.Unmap(&staging_res, 0) };
    drop(ctx);
    bgra_to_rgba(&mut bgra);
    Ok(Frame {
        width,
        height,
        rgba: bgra,
    })
}

fn bgra_to_rgba(buf: &mut [u8]) {
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2);
        if px[3] == 0 {
            px[3] = 255;
        }
    }
}

/// Hot path: the image the session policy serves for `monitor` at this press. The 50 ms bound
/// only applies to a living session that never delivered an image yet.
pub fn grab_screen(monitor: MonitorId) -> Result<Frame, CaptureError> {
    ensure_com();
    engine().grab(monitor, Duration::from_millis(50))
}

/// Serial of the open session of `monitor` (diagnostic: a reopening changes it). `None` when
/// the screen is not armed.
pub fn session_serial(monitor: MonitorId) -> Option<u64> {
    engine().feed_of(monitor, |feed| feed.serial)
}

#[cfg(test)]
mod tests {
    #[test]
    fn grab_screen_body_has_no_session_create() {
        let src = include_str!("wgc.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod");
        let needle = "fn grab_screen";
        let start = prod.find(needle).expect("grab_screen");
        let rest = &prod[start..];
        let brace = rest.find('{').expect("{");
        let mut depth = 0i32;
        let mut end = brace;
        for (i, ch) in rest.char_indices().skip(brace) {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &rest[..=end];
        for forbidden in ["CreateCaptureSession", "StartCapture", "CreateFreeThreaded"] {
            assert!(
                !body.contains(forbidden),
                "grab_screen is the hot path: {forbidden} is arm-only:\n{body}"
            );
        }
        assert!(
            body.contains("from_millis(50)") || body.contains("HOT_WAIT"),
            "grab_screen waits at most 50 ms:\n{body}"
        );
    }

    use novashot_core::Capture;

    use super::{engine, MonitorId};
    use crate::WindowsCapture;

    /// Serial of the production session of `monitor`.
    fn production_serial(monitor: MonitorId) -> Option<u64> {
        engine().feed_of(monitor, |feed| feed.serial)
    }

    /// What the `GraphicsCaptureItem.Closed` handler does to the production session of
    /// `monitor`: the only gesture of the OS this test stands in for.
    fn close_production_item(monitor: MonitorId) {
        engine().feed_of(monitor, |feed| feed.mailbox.mark_closed());
    }

    /// Point 8 — le câblage de production, pas seulement le cœur injectable :
    /// `WindowsCapture::capture_screen` → `grab_screen` → politique → WGC réel. Bureau réel,
    /// comme `armed_capture_screen_matches_monitor_size` ; aucune image n'est écrite.
    #[test]
    fn a_closed_production_session_is_reopened_by_capture_screen() {
        // Deux armements concurrents ouvriraient chacun les sessions, le second remplaçant le
        // premier : le numéro de série changerait sans réouverture (faux vert vu le 2026-11-11).
        let _desktop = crate::REAL_DESKTOP
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let listed = WindowsCapture::placements().expect("placements");
        WindowsCapture::arm(&listed).expect("arm WGC");
        let hit = listed[0];
        let before = production_serial(hit.id).expect("armed session");

        close_production_item(hit.id);
        let frame = WindowsCapture::new()
            .capture_screen(hit.id)
            .unwrap_or_else(|err| panic!("a closed session is reopened, not failed: {err}"));

        assert_eq!(
            (frame.width, frame.height),
            (hit.width, hit.height),
            "the reopened session captures this monitor: {hit:?}"
        );
        let after = production_serial(hit.id).expect("still armed");
        assert_ne!(
            before, after,
            "the production capture served the closed session {before} instead of reopening it"
        );
    }

    /// Quitter : `WindowsCapture::disarm` ferme toutes les sessions de production. Bureau réel ;
    /// aucune image écrite.
    #[test]
    fn disarm_closes_every_production_session() {
        let _desktop = crate::REAL_DESKTOP
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let listed = WindowsCapture::placements().expect("placements");
        WindowsCapture::arm(&listed).expect("arm WGC");
        for hit in &listed {
            assert!(production_serial(hit.id).is_some(), "armed: {hit:?}");
        }
        WindowsCapture::disarm().expect("disarm");
        for hit in &listed {
            assert_eq!(
                production_serial(hit.id),
                None,
                "Quitter leaves no capture session open: {hit:?}"
            );
        }
    }

    /// Point 10 — le câblage de production de l'arrière-plan : une session de production marquée
    /// fermée est rouverte **sans aucun appui** — seul le fil lancé par l'armement le peut.
    /// Bureau réel ; aucune capture n'est demandée, aucune image écrite.
    #[test]
    fn a_closed_production_session_is_reopened_in_the_background() {
        use std::time::{Duration, Instant};

        let _desktop = crate::REAL_DESKTOP
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let listed = WindowsCapture::placements().expect("placements");
        WindowsCapture::arm(&listed).expect("arm WGC");
        let hit = listed[0];
        let before = production_serial(hit.id).expect("armed session");

        close_production_item(hit.id);
        // Une passe toutes les 250 ms, une réouverture ≤ 800 ms : 5 s laissent une large marge.
        let deadline = Instant::now() + Duration::from_secs(5);
        while production_serial(hit.id) == Some(before) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let after = production_serial(hit.id);
        assert!(
            after.is_some_and(|serial| serial != before),
            "no press was made: the background thread must reopen the closed session {before}, \
             got {after:?}"
        );
    }

    /// Point 11 — le fil d'arrière-plan : lancé une fois par l'armement, nommé, à lui seul (ni
    /// le thread UI ni un appui), cadencé par `REFRESH_TICK` ; le chemin chaud ne l'appelle
    /// jamais. Garde de structure (texte, commentaires retirés) : l'effet est au point 10.
    #[test]
    fn the_background_refresh_runs_on_its_own_thread() {
        let prod = prod_without_comments();
        let arming = body_of(&prod, "arm_placements");
        assert!(
            arming.contains("start_refresher()"),
            "arming starts the background thread:\n{arming}"
        );
        let start = body_of(&prod, "start_refresher");
        for needed in [
            "call_once",
            "thread::Builder",
            ".name(",
            ".spawn(",
            "ensure_com()",
            "sleep(REFRESH_TICK)",
            "engine().refresh()",
        ] {
            assert!(
                start.contains(needed),
                "the background thread needs {needed}:\n{start}"
            );
        }
        let grab = body_of(&prod, "grab_screen");
        assert!(
            !grab.contains("refresh"),
            "the press never runs the background pass:\n{grab}"
        );
    }

    fn prod_without_comments() -> String {
        let src = include_str!("wgc.rs");
        let prod = src.split("#[cfg(test)]").next().expect("prod");
        prod.lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Body of the first `fn {name}` (identifier, not prefix) of `src`.
    fn body_of<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let mut from = 0;
        loop {
            let at = from + src[from..].find(&needle).unwrap_or_else(|| panic!("fn {name}"));
            let after = at + needle.len();
            if src[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                from = after;
                continue;
            }
            let open = at + src[at..].find('{').expect("{");
            let mut depth = 0i32;
            for (i, ch) in src[open..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return &src[open..=open + i];
                        }
                    }
                    _ => {}
                }
            }
            panic!("fn {name}: unclosed");
        }
    }

    /// Points 1c et 9 — ce que le natif doit relever pour que la politique juge une session :
    /// un pool à deux tampons (un en attente, un libre pour l'arrivée suivante), l'abonnement
    /// `Closed` et son retrait, la perte du périphérique, son abandon au renouvellement. Garde
    /// de structure (texte, commentaires retirés) : l'effet réel est au banc.
    #[test]
    fn the_native_feed_reports_what_kills_a_session() {
        let prod = prod_without_comments();
        assert!(
            prod.contains("const POOL_BUFFERS: i32 = 2;"),
            "one buffer kept pending, one free for the next arrival"
        );
        let arm = body_of(&prod, "arm");
        assert!(
            arm.contains("POOL_BUFFERS") && arm.contains("CreateFreeThreaded"),
            "the pool is born with POOL_BUFFERS:\n{arm}"
        );
        assert!(
            arm.contains(".Closed(") && arm.contains("mark_closed"),
            "the session subscribes to GraphicsCaptureItem.Closed and marks its mailbox:\n{arm}"
        );
        let session_drop = body_of(
            prod.split("impl Drop for WgcSession")
                .nth(1)
                .expect("WgcSession closes on drop"),
            "drop",
        );
        assert!(
            session_drop.contains("RemoveClosed"),
            "closing a session withdraws its Closed handler:\n{session_drop}"
        );
        let lost = body_of(&prod, "device_lost");
        assert!(
            lost.contains("GetDeviceRemovedReason"),
            "a lost device is read from D3D, not assumed:\n{lost}"
        );
        let renew = body_of(&prod, "renew_device");
        assert!(
            renew.contains(".renew(generation)"),
            "renewing hands the generation read before the loss to the device holder:\n{renew}"
        );
        let holder = body_of(&prod, "renew");
        assert!(
            holder.contains("= None"),
            "renewing drops the lost device so the next opening creates one:\n{holder}"
        );
    }

    /// Point 6 — le porteur natif du périphérique : renouveler la génération courante abandonne
    /// le périphérique et passe à la suivante ; une génération périmée (un autre écran a déjà
    /// renouvelé) ne touche à rien — le gel parallèle ne crée qu'un périphérique neuf. Sans GPU :
    /// le porteur est générique, un `u8` tient lieu de périphérique.
    #[test]
    fn the_native_device_is_renewed_once_per_generation() {
        use std::sync::Arc;

        let lost = Arc::new(1u8);
        let mut device = super::Device {
            held: Some(Arc::clone(&lost)),
            generation: 3,
        };
        device.renew(3);
        assert!(device.held.is_none(), "the lost device of generation 3 is dropped");
        assert_eq!(device.generation, 4, "the next device is generation 4");

        let renewed = Arc::new(2u8);
        device.held = Some(Arc::clone(&renewed));
        device.renew(3);
        assert!(
            device
                .held
                .as_ref()
                .is_some_and(|held| Arc::ptr_eq(held, &renewed)),
            "a second screen that saw generation 3 must not drop the device renewed for it"
        );
        assert_eq!(device.generation, 4, "a stale renewal does not move the generation");
    }
}
