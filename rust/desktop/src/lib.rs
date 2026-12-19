use napi_derive::napi;

mod shared {
    include!("../../browser.rs");

    pub fn sized(text: &str, fallback: u32) -> u32 {
        if text.len() > 4096 {
            return fallback;
        }
        SIZES.with(|buf| buf.borrow_mut()[..text.len()].copy_from_slice(text.as_bytes()));
        icon_size(text.len(), fallback)
    }

    pub fn batches(input: &[u32], budget: u32, max_items: usize) -> Vec<u32> {
        if input.len() > 200 {
            return vec![];
        }
        LENGTHS.with(|buf| buf.borrow_mut()[..input.len()].copy_from_slice(input));
        let n = translation_batches(input.len(), budget, max_items);
        LENGTHS.with(|buf| buf.borrow()[..n].to_vec())
    }
}

#[napi]
pub fn revision() -> u32 {
    1
}

#[napi(js_name = "sleep_setting")]
pub fn setting(memory: u32, value: f64) -> f64 {
    shared::sleep_setting(memory != 0, value)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn newer(
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    e: u32,
    f: u32,
    g: u32,
    h: u32,
    i: u32,
    j: u32,
) -> bool {
    shared::newer(a, b, c, d, e, f, g, h, i, j)
}

#[napi(js_name = "begin_plan")]
pub fn begin() {
    shared::begin_plan();
}
#[napi(js_name = "add_tab")]
pub fn add(id: u32, pid: u32, mb: u32, last: f64) {
    shared::add_tab(id, pid, mb, last);
}
#[napi(js_name = "finish_plan")]
pub fn finish(limit: f64) -> f64 {
    shared::finish_plan(limit)
}
#[napi(js_name = "next_tab")]
pub fn pop() -> u32 {
    shared::next_tab()
}

#[napi]
pub fn icon_dimensions(text: String, fallback: u32) -> u32 {
    shared::sized(&text, fallback)
}
#[napi(js_name = "icon_rank")]
pub fn rank(size: u32) -> u32 {
    shared::icon_rank(size)
}
#[napi(js_name = "icon_fresh")]
pub fn fresh(age: f64, found: u32) -> bool {
    shared::icon_fresh(age, found != 0)
}
#[napi(js_name = "download_speed")]
pub fn speed(bytes: f64, ms: f64) -> f64 {
    shared::download_speed(bytes, ms)
}
#[napi(js_name = "download_percent")]
pub fn percent(bytes: f64, total: f64) -> i32 {
    shared::download_percent(bytes, total)
}
#[napi(js_name = "capture_extent")]
pub fn extent(v: f64, vertical: u32) -> u32 {
    shared::capture_extent(v, vertical != 0)
}
#[napi(js_name = "tile_height")]
pub fn tile(h: u32, y: u32) -> u32 {
    shared::tile_height(h, y)
}
#[napi(js_name = "mini_opacity")]
pub fn opacity(v: f64) -> f64 {
    shared::mini_opacity(v)
}
#[napi]
pub fn batch_ends(input: Vec<u32>, budget: u32, max_items: u32) -> Vec<u32> {
    shared::batches(&input, budget, max_items as usize)
}

// Each search window owns a separate order; no cross-profile cache state.
#[napi]
pub struct SuggestionOrder {
    slots: Vec<i32>,
}
#[napi]
impl SuggestionOrder {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            slots: (0..300).collect(),
        }
    }
    #[napi(js_name = "reset_cache")]
    pub fn reset(&mut self) {
        self.slots = (0..300).collect();
    }
    #[napi]
    pub fn touch(&mut self, request: i32) -> i32 {
        let index = if request < 0 {
            0
        } else {
            let Some(i) = self.slots.iter().position(|v| *v == request) else {
                return -1;
            };
            i
        };
        let id = self.slots[index];
        self.slots[index..].rotate_left(1);
        id
    }
}
