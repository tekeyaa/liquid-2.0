//! Native window surfaces share one OpenGL context and one Servo runtime.
//! Offscreen tab framebuffers remain attached to that context when moved.
use std::{collections::HashMap, io, rc::Rc};
use servo::{RenderingContext, WindowRenderingContext};
use surfman::{Surface, SurfaceAccess, SurfaceType};
use winit::{dpi::{LogicalSize, PhysicalSize}, event_loop::ActiveEventLoop,
    raw_window_handle::HasWindowHandle, window::{Window, WindowId}};

#[derive(Clone, Copy, Debug)]
pub enum Action { New, Detach(usize) }

pub fn create_window(event_loop: &ActiveEventLoop) -> Result<Window, winit::error::OsError> {
    event_loop.create_window(Window::default_attributes().with_title("Luminary")
        .with_inner_size(LogicalSize::new(1200.0,780.0))
        .with_min_inner_size(LogicalSize::new(700.0,460.0)))
}

fn size(window: &Window) -> PhysicalSize<u32> {
    let s = window.inner_size();
    PhysicalSize::new(s.width.max(1),s.height.max(1))
}

pub struct Surfaces {
    context: Rc<WindowRenderingContext>,
    bound: Option<WindowId>,
    parked: HashMap<WindowId, Surface>,
}

impl Surfaces {
    pub fn new(context: Rc<WindowRenderingContext>, first: WindowId) -> Self {
        Self { context, bound: Some(first), parked: HashMap::new() }
    }

    pub fn register(&mut self, window: &Window) -> io::Result<()> {
        let s = size(window);
        let (device, context) = self.context.surfman_details();
        let widget = device.connection().create_native_widget_from_window_handle(
            window.window_handle().map_err(io::Error::other)?,
            euclid::default::Size2D::new(s.width as i32,s.height as i32))
            .map_err(|e| io::Error::other(format!("Native window surface: {e:?}")))?;
        let surface = device.create_surface(&context,SurfaceAccess::GPUOnly,
            SurfaceType::Widget { native_widget: widget })
            .map_err(|e| io::Error::other(format!("Create window surface: {e:?}")))?;
        self.parked.insert(window.id(),surface);
        Ok(())
    }

    pub fn activate(&mut self, window: &Window) -> io::Result<()> {
        let target = window.id();
        let switching = self.bound != Some(target);
        if switching {
            let (device, mut context) = self.context.surfman_details();
            let next = self.parked.remove(&target).ok_or_else(|| io::Error::other("Missing window surface"))?;
            let old = match device.unbind_surface_from_context(&mut context) {
                Ok(old) => old,
                Err(e) => {
                    self.parked.insert(target,next);
                    return Err(io::Error::other(format!("Unbind surface: {e:?}")));
                }
            };
            let previous = self.bound.take();
            if let (Some(id),Some(surface)) = (previous,old) {
                self.parked.insert(id,surface);
            }
            if let Err((error,surface)) = device.bind_surface_to_context(&mut context,next) {
                self.parked.insert(target,surface);
                // Restore the old surface after a failed switch.
                if let Some(id) = previous && let Some(old) = self.parked.remove(&id) {
                    match device.bind_surface_to_context(&mut context,old) {
                        Ok(()) => self.bound = Some(id),
                        Err((_,old)) => { self.parked.insert(id,old); }
                    }
                }
                return Err(io::Error::other(format!("Bind surface: {error:?}")));
            }
            self.bound = Some(target);
        }
        self.context.make_current().map_err(|e| io::Error::other(format!("Activate GL: {e:?}")))?;
        let s = size(window);
        if switching || self.context.size() != s { self.context.resize(s); }
        Ok(())
    }

    pub fn remove_parked(&mut self, id: WindowId) {
        if let Some(mut surface) = self.parked.remove(&id) {
            let (device,mut context) = self.context.surfman_details();
            let _ = device.destroy_surface(&mut context,&mut surface);
        }
    }
}

impl Drop for Surfaces {
    fn drop(&mut self) {
        for id in self.parked.keys().copied().collect::<Vec<_>>() { self.remove_parked(id); }
    }
}

pub fn outside(position: Option<egui::Pos2>, size: PhysicalSize<u32>) -> bool {
    position.is_none_or(|p| p.x < 0.0 || p.y < 0.0 || p.x >= size.width as f32 || p.y >= size.height as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_must_finish_outside_window() {
        let s = PhysicalSize::new(700,460);
        assert!(outside(None,s));
        assert!(outside(Some(egui::pos2(-1.0,20.0)),s));
        assert!(outside(Some(egui::pos2(700.0,10.0)),s));
        assert!(!outside(Some(egui::pos2(699.0,459.0)),s));
    }
}
