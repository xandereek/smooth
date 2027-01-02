//! When a screen shows its next picture, and how the compositor counts time. Nothing here runs while nothing moves.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, WaitForSingleObject, THREAD_PRIORITY_HIGHEST};
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::{CompositionBatchTypes, Compositor};

/// Wakes up the main thread. Called from others.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

fn output(monitor: isize) -> Option<IDXGIOutput> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for out in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                if out.GetDesc().is_ok_and(|d| d.Monitor == HMONITOR(monitor as _)) {
                    return Some(out);
                }
            }
        }
        None
    }
}

/// This thread has little to do, but that at once.
pub(crate) fn hurry() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

/// Cached compositor frame period in nanoseconds; refreshed on startup and display changes (`measure`).
static STEP_NS: AtomicU64 = AtomicU64::new(0);

fn query_step() -> Duration {
    let mut t = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let rate = unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut t) }.map(|_| t.rateRefresh);
    match rate {
        Ok(r) if r.uiNumerator > 0 && r.uiDenominator > 0 => Duration::from_secs_f64(r.uiDenominator as f64 / r.uiNumerator as f64),
        _ => Duration::from_micros(16_667),
    }
}

/// How long the compositor takes for one picture. It has one clock for all screens, that of the fastest.
pub fn step() -> Duration {
    let ns = STEP_NS.load(Relaxed);
    if ns != 0 {
        return Duration::from_nanos(ns);
    }
    let d = query_step();
    STEP_NS.store(d.as_nanos().max(1) as u64, Relaxed);
    d
}

/// Wakes up the main thread for the next picture of one screen, and only when asked. Each screen has its own: with two of them
/// at 540 and 240 Hz the compositor goes at 540, and so do its swap chains.
pub(crate) struct Clock {
    ask: mpsc::Sender<u32>,
    waits: Arc<AtomicBool>,
}
impl Clock {
    /// `taken` is signalled once the compositor has taken what was drawn last. It belongs to the clock.
    pub fn new(monitor: isize, taken: HANDLE, wake: Wake) -> Clock {
        let (ask, asked) = mpsc::channel::<u32>();
        let waits = Arc::new(AtomicBool::new(false));
        let (taken, done) = (taken.0 as isize, waits.clone());
        let work = move || {
            hurry();
            let (out, mut last, mut due) = (output(monitor), Instant::now(), None);
            // Ends with the screen it is for.
            while let Ok(most) = asked.recv() {
                loop {
                    let shown = out.as_ref().is_some_and(|o| unsafe { o.WaitForVBlank().is_ok() });
                    // Without an output, as over remote desktop. One that is off may also say at once that it is done.
                    if !shown || last.elapsed() < Duration::from_micros(200) {
                        std::thread::sleep(step());
                    }
                    last = Instant::now();
                    if lets(&mut due, last, most) {
                        break;
                    }
                }
                // A graphics card that cannot keep up leaves out pictures, and none wait in line that are late already. While
                // the screen is off nobody takes anything, so not for ever.
                unsafe { WaitForSingleObject(HANDLE(taken as _), 100) };
                done.store(false, Relaxed);
                wake();
            }
            let _ = unsafe { CloseHandle(HANDLE(taken as _)) };
        };
        // Without the thread nothing ever waits, and every change is drawn at once.
        let _ = std::thread::Builder::new().name("frames".into()).spawn(work);
        Clock { ask, waits }
    }
    /// Call `wake` for the next picture, but not more than `most` times a second; 0 is no limit.
    pub fn next(&self, most: u32) {
        // First, because it may be answered right away.
        self.waits.store(true, Relaxed);
        if self.ask.send(most).is_err() {
            self.waits.store(false, Relaxed);
        }
    }
    /// It will come, so there is nothing to draw until then.
    pub fn waiting(&self) -> Arc<AtomicBool> {
        self.waits.clone()
    }
}

/// Whether to draw at `now` with that limit. 60 of 144 stay 60 on average.
fn lets(due: &mut Option<Instant>, now: Instant, most: u32) -> bool {
    if most == 0 {
        return true;
    }
    let every = Duration::from_secs_f64(1.0 / most as f64);
    // Vertical blanks are not that exact.
    if due.is_some_and(|d| now + Duration::from_micros(500) < d) {
        return false;
    }
    *due = Some(due.filter(|d| now < *d + every).unwrap_or(now) + every);
    true
}

/// Something moves for that long: a panel, or a list under the wheel. A screen with a dynamic rate goes to its highest one until
/// then. Cheap enough to call with every turn of the wheel, and without effect where Windows cannot do it.
pub fn moving(time: Duration) {
    type Boost = unsafe extern "system" fn(BOOL) -> HRESULT;
    static UNTIL: OnceLock<Option<mpsc::Sender<Instant>>> = OnceLock::new();
    let until = UNTIL.get_or_init(|| {
        // Only Windows 11 has it.
        let boost: Boost = unsafe { std::mem::transmute(GetProcAddress(LoadLibraryW(w!("dcomp.dll")).ok()?, s!("DCompositionBoostCompositorClock"))?) };
        let (tx, rx) = mpsc::channel::<Instant>();
        let work = move || {
            while let Ok(mut until) = rx.recv() {
                let _ = unsafe { boost(true.into()) };
                while let Ok(more) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    until = until.max(more);
                }
                let _ = unsafe { boost(false.into()) };
            }
        };
        std::thread::Builder::new().name("boost".into()).spawn(work).ok().map(|_| tx)
    });
    if let Some(tx) = until.as_ref().filter(|_| !time.is_zero()) {
        let _ = tx.send(Instant::now() + time);
    }
}

/// As bits; 0 is not known yet.
static PACE: AtomicU64 = AtomicU64::new(0);
/// How fast time goes for what the compositor moves. Measured, not documented: on a screen of 540 Hz, where a picture takes
/// 1.85 ms, it goes forward by 2 ms with each, so springs run 8 % faster than they were told to.
pub(crate) fn pace() -> f64 {
    Some(f64::from_bits(PACE.load(Relaxed))).filter(|p| *p > 0.0).unwrap_or(1.0)
}
/// Find that out, on a thread of its own and in a second. For when screens came, went or changed.
pub fn measure() {
    STEP_NS.store(query_step().as_nanos().max(1) as u64, Relaxed);
    let work = || {
        // Right after a start, or a change of screens, everything is too busy to be on time.
        std::thread::sleep(Duration::from_secs(3));
        if let Some(p) = race().ok().flatten().filter(|p| (0.8..1.25).contains(p)) {
            PACE.store(p.to_bits(), Relaxed);
        }
    };
    let _ = std::thread::Builder::new().name("pace".into()).spawn(work);
}
/// Two animations of nothing that end a second apart. How long it takes to hear about an end is in both, so it does not count.
fn race() -> Result<Option<f64>> {
    unsafe {
        let how = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = CreateDispatcherQueueController(how)?;
        let c = Compositor::new()?;
        let (props, (tx, rx)) = (c.CreatePropertySet()?, mpsc::channel());
        let mut batches = vec![];
        for (name, ms) in [(h!("a"), 100), (h!("b"), 1100)] {
            props.InsertScalar(name, 0.0)?;
            let batch = c.CreateScopedBatch(CompositionBatchTypes::Animation)?;
            let x = c.CreateScalarKeyFrameAnimation()?;
            x.InsertKeyFrame(1.0, 1.0)?;
            x.SetDuration(TimeSpan { Duration: ms * 10_000 })?;
            props.StartAnimation(name, &x)?;
            batch.End()?;
            let tx = tx.clone();
            batch.Completed(&TypedEventHandler::new(move |_, _| {
                let _ = tx.send(Instant::now());
                Ok(())
            }))?;
            batches.push(batch);
        }
        // Whatever happens, the thread ends.
        SetTimer(None, 0, 500, None);
        let (start, mut ends, mut m) = (Instant::now(), vec![], MSG::default());
        while ends.len() < 2 && start.elapsed() < Duration::from_secs(3) && GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
            ends.extend(rx.try_iter());
        }
        Ok(ends.get(1).map(|end| 1.0 / (*end - ends[0]).as_secs_f64()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_kept_on_average_at_any_rate() {
        for (hz, most, want) in [(60, 0, 60), (540, 0, 540), (540, 60, 60), (240, 60, 60), (144, 60, 60), (165, 120, 120), (60, 60, 60), (60, 240, 60)] {
            let (t0, mut due) = (Instant::now(), None);
            let drawn = (0..hz * 4).filter(|i| lets(&mut due, t0 + Duration::from_secs_f64(*i as f64 / hz as f64), most)).count() as i32;
            assert!((drawn - want * 4).abs() <= 2, "{most} of {hz}: {drawn} in 4 s");
        }
    }
    #[test]
    fn after_a_pause_a_limit_starts_over() {
        let (t0, mut due, ms) = (Instant::now(), None, Duration::from_millis);
        assert!(lets(&mut due, t0, 60) && !lets(&mut due, t0 + ms(2), 60));
        assert!(lets(&mut due, t0 + ms(5000), 60), "at once");
        assert!(!lets(&mut due, t0 + ms(5002), 60), "and there is nothing to catch up on");
    }
}
