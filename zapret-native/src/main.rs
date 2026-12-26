#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod diagnostics;
mod platform;
mod proxy;
mod ui;
use base64::Engine;
use eframe::egui;

fn asset(data:&str)->Result<image::RgbaImage,Box<dyn std::error::Error>>{
    let bytes=base64::engine::general_purpose::STANDARD.decode(data.trim())?;
    Ok(image::load_from_memory(&bytes)?.to_rgba8())
}

fn run()->eframe::Result<()>{
    let icon=asset(include_str!("../assets/star.b64")).ok().map(|im| {
        let (width,height)=im.dimensions(); egui::IconData{rgba:im.into_raw(),width,height}
    });
    let mut viewport=egui::ViewportBuilder::default().with_title("Luminary Zapret")
        .with_inner_size([1000.0,720.0]).with_min_inner_size([760.0,560.0])
        .with_transparent(true);
    if let Some(icon)=icon{viewport=viewport.with_icon(icon);}
    let options=eframe::NativeOptions{viewport,renderer:if std::env::args().any(|arg|arg=="--glow"){eframe::Renderer::Glow}else{eframe::Renderer::Wgpu},..Default::default()};
    eframe::run_native("Luminary Zapret",options,Box::new(|cc|Ok(Box::new(ui::App::new(cc)))))
}

fn main(){
    if let Err(error)=run(){
        let path=std::env::var_os("LUMINARY_STARTUP_LOG").map(std::path::PathBuf::from)
            .or_else(||std::env::var_os("LOCALAPPDATA").map(|dir|std::path::PathBuf::from(dir).join("Luminary-Zapret-startup.log")))
            .unwrap_or_else(||std::env::temp_dir().join("Luminary-Zapret-startup.log"));
        let _=std::fs::write(&path,format!("{error:#?}"));
        eprintln!("{error:#?}");
        std::process::exit(1);
    }
}
