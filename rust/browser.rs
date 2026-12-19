// rustup target add wasm32-unknown-unknown
// node scripts/build-rust.cjs
use std::cell::RefCell;

#[no_mangle]
pub extern "C" fn sleep_setting(memory: bool, value: f64) -> f64 {
    let choices = if memory { [1024, 1536, 2048, 3072] } else { [5, 10, 20, 60] };
    if choices.iter().any(|&v| value == f64::from(v)) { value } else { 0.0 }
}

// Each cache has its own Wasm instance. Only slot numbers cross the boundary.
const CAP: usize = 300;
thread_local! {
    static ORDER: RefCell<[u16; CAP]> = const { RefCell::new([0; CAP]) };
}

#[no_mangle]
pub extern "C" fn reset_cache() {
    ORDER.with(|order| {
        for (i, slot) in order.borrow_mut().iter_mut().enumerate() {
            *slot = i as u16;
        }
    });
}

// A negative request allocates the least recently used slot.
#[no_mangle]
pub extern "C" fn touch(request: i32) -> i32 {
    ORDER.with(|order| {
        let mut slots = order.borrow_mut();
        let pos = if request < 0 { 0 } else {
            match slots.iter().position(|&id| i32::from(id) == request) {
                Some(i) => i,
                None => return -1,
            }
        };
        let id = slots[pos];
        slots[pos..].rotate_left(1);
        i32::from(id)
    })
}
// beta < beta.N < stable. Compare the release number before the channel.
#[no_mangle]
pub extern "C" fn newer(
    major: u32, minor: u32, patch: u32, channel: u32, build: u32,
    old_major: u32, old_minor: u32, old_patch: u32, old_channel: u32, old_build: u32,
) -> bool {
    (major, minor, patch, channel, build) >
        (old_major, old_minor, old_patch, old_channel, old_build)
}

// A renderer can serve multiple tabs. A protected tab keeps its process alive.
use std::collections::BTreeMap;

#[derive(Default)]
struct Process {
    mb: u32,
    newest: f64,
    protected: bool,
    ids: Vec<u32>,
}

#[derive(Default)]
struct Planner {
    processes: BTreeMap<u32, Process>,
    selected: Vec<u32>,
}

thread_local! {
    static PLANNER: RefCell<Planner> = RefCell::new(Planner::default());
}

#[no_mangle]
pub extern "C" fn begin_plan() {
    PLANNER.with(|p| *p.borrow_mut() = Planner::default());
}

#[no_mangle]
pub extern "C" fn add_tab(id: u32, pid: u32, mb: u32, last_active: f64) {
    if pid == 0 { return; }
    PLANNER.with(|p| {
        let mut planner = p.borrow_mut();
        let process = planner.processes.entry(pid).or_default();
        process.mb = process.mb.max(mb);
        process.protected |= !last_active.is_finite() || last_active < 0.0;
        process.newest = process.newest.max(last_active);
        process.ids.push(id);
    });
}

#[no_mangle]
pub extern "C" fn finish_plan(limit: f64) -> f64 {
    PLANNER.with(|p| {
        let mut planner = p.borrow_mut();
        let mut groups: Vec<_> = std::mem::take(&mut planner.processes).into_values().collect();
        let total: f64 = groups.iter().fold(0.0, |sum, g| sum + f64::from(g.mb));
        if !limit.is_finite() || limit <= 0.0 || total <= limit { return total; }
        groups.retain(|g| !g.protected && g.mb > 0);
        groups.sort_unstable_by(|a, b| a.newest.total_cmp(&b.newest)
            .then_with(|| a.ids[0].cmp(&b.ids[0])));
        let mut remaining = total;
        for group in groups {
            if remaining <= limit * 0.85 { break; }
            remaining -= f64::from(group.mb);
            planner.selected.extend(group.ids);
        }
        total
    })
}

#[no_mangle]
pub extern "C" fn next_tab() -> u32 {
    PLANNER.with(|p| p.borrow_mut().selected.pop().unwrap_or(0))
}

// HTML link sizes and manifest icons use the same ASCII grammar.
thread_local! {
    static SIZES: RefCell<[u8; 4096]> = const { RefCell::new([0; 4096]) };
}

#[no_mangle]
pub extern "C" fn sizes_buffer() -> *mut u8 {
    SIZES.with(|buf| buf.borrow_mut().as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn icon_size(len: usize, fallback: u32) -> u32 {
    SIZES.with(|buf| {
        let bytes = buf.borrow();
        let Some(input) = bytes.get(..len).and_then(|b| std::str::from_utf8(b).ok()) else {
            return fallback;
        };
        input.split_ascii_whitespace().filter_map(|token| {
            let (w,h) = token.split_once(['x','X'])?;
            let w = w.parse::<u32>().ok()?;
            let h = h.parse::<u32>().ok()?;
            let side = w.min(h);
            (side > 0 && side <= 65535).then_some(side)
        }).max().unwrap_or(fallback)
    })
}

#[no_mangle]
pub extern "C" fn icon_rank(side: u32) -> u32 {
    side.min(512).abs_diff(192)
}

#[no_mangle]
pub extern "C" fn icon_fresh(age_ms: f64, found: bool) -> bool {
    let days = if found { 14.0 } else { 1.0 };
    age_ms >= 0.0 && age_ms < days * 86_400_000.0
}

#[no_mangle]
pub extern "C" fn download_speed(bytes: f64, elapsed_ms: f64) -> f64 {
    if bytes.is_finite() && bytes > 0.0 && elapsed_ms.is_finite() && elapsed_ms > 0.0 {
        bytes * 1000.0 / elapsed_ms
    } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn download_percent(received: f64, total: f64) -> i32 {
    if !total.is_finite() || total <= 0.0 || !received.is_finite() { return -1; }
    (received / total * 100.0).round().clamp(0.0, 100.0) as i32
}

#[no_mangle]
pub extern "C" fn capture_extent(value: f64, vertical: bool) -> u32 {
    if !value.is_finite() || value <= 0.0 { return 0; }
    value.ceil().min(if vertical { 30000.0 } else { 4000.0 }) as u32
}

#[no_mangle]
pub extern "C" fn tile_height(height: u32, y: u32) -> u32 {
    height.saturating_sub(y).min(4000)
}

#[no_mangle]
pub extern "C" fn mini_opacity(value: f64) -> f64 {
    if value.is_finite() { value.clamp(0.3, 1.0) } else { 1.0 }
}

// The IPC entry point accepts up to 200 lines. No page text crosses this ABI.
thread_local! {
    static LENGTHS: RefCell<[u32; 200]> = const { RefCell::new([0; 200]) };
}

#[no_mangle]
pub extern "C" fn lengths_buffer() -> *mut u32 {
    LENGTHS.with(|buf| buf.borrow_mut().as_mut_ptr())
}

// Replace lengths with exclusive batch ends. Keep an oversized line intact.
#[no_mangle]
pub extern "C" fn translation_batches(count: usize, budget: u32, max_items: usize) -> usize {
    if count == 0 || count > 200 || max_items == 0 { return 0; }
    LENGTHS.with(|buf| {
        let mut lengths = buf.borrow_mut();
        let (mut first, mut batches, mut used) = (0, 0, 0_u64);
        for i in 0..count {
            let length = u64::from(lengths[i]);
            if i > first && (used + length > u64::from(budget) || i - first >= max_items) {
                lengths[batches] = i as u32;
                batches += 1;
                first = i;
                used = 0;
            }
            used += length + 3;
        }
        lengths[batches] = count as u32;
        batches + 1
    })
}
