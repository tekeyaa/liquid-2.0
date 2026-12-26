use crate::{diagnostics,platform,proxy};
use eframe::egui::{self,Color32,CornerRadius,FontId,RichText,Stroke,Vec2};
use std::{collections::VecDeque,path::PathBuf,sync::mpsc,time::{Duration,Instant}};

const GOLD:Color32=Color32::from_rgb(248,225,182);
const TEXT:Color32=Color32::from_rgb(245,245,243);
const MUTED:Color32=Color32::from_rgb(172,177,185);
const GREEN:Color32=Color32::from_rgb(166,217,162);
const RED:Color32=Color32::from_rgb(255,157,150);
const DARK:Color32=Color32::from_rgb(23,25,30);

#[derive(Clone,Copy,PartialEq,Eq)]
enum Status{Stopped,Starting,Running,Stopping,Error}
impl Status{
    fn running(self)->bool{self==Self::Running}
    fn label(self)->&'static str{match self{Self::Stopped=>"Сервис остановлен",Self::Starting=>"Запуск…",Self::Running=>"Сервис запущен",Self::Stopping=>"Остановка…",Self::Error=>"Ошибка запуска"}}
    fn color(self)->Color32{match self{Self::Running=>GREEN,Self::Error=>RED,Self::Starting|Self::Stopping=>GOLD,Self::Stopped=>MUTED}}
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Page{Home,Diagnostics}
pub struct App{
    logo:Option<egui::TextureHandle>,
    capture:Option<(PathBuf,Instant,bool)>,
    backdrop:bool,
    glass:bool,
    motion:bool,
    root:PathBuf,
    status:Status,
    service:Option<proxy::Service>,
    events_tx:mpsc::Sender<proxy::Event>,
    events_rx:mpsc::Receiver<proxy::Event>,
    system_proxy:Option<platform::ProxyGuard>,
    voice:Option<platform::Voice>,
    voice_pending:Option<mpsc::Receiver<std::io::Result<platform::Voice>>>,
    voice_stopping:bool,
    voice_available:bool,
    diagnostic:Option<mpsc::Receiver<Vec<diagnostics::ResultRow>>>,
    rows:Vec<diagnostics::ResultRow>,
    notice:String,
    page:Page,
    page_changed:Instant,
    settings:bool,
    since:Option<Instant>,
    metrics:proxy::Sample,
    last_sample:Instant,
    history:VecDeque<(u64,u64)>,
}
impl App{
    pub fn new(cc:&eframe::CreationContext<'_>)->Self{
        style(&cc.egui_ctx);
        let logo=crate::asset(include_str!("../assets/logo.b64")).ok().map(|im|{
            let (w,h)=im.dimensions();cc.egui_ctx.load_texture("luminary-original",egui::ColorImage::from_rgba_unmultiplied([w as usize,h as usize],im.as_raw()),egui::TextureOptions::LINEAR)
        });
        let root=std::env::current_exe().ok().and_then(|p|p.parent().map(|p|p.to_owned())).unwrap_or_default();
        let voice_available=platform::voice_available(&root);
        let (events_tx,events_rx)=mpsc::channel();
        Self{logo,capture:std::env::var_os("LUMINARY_CAPTURE").map(|p|(PathBuf::from(p),Instant::now(),false)),backdrop:platform::backdrop(cc),glass:true,motion:true,root,status:Status::Stopped,service:None,events_tx,events_rx,
            system_proxy:None,voice:None,voice_pending:None,voice_stopping:false,voice_available,diagnostic:None,rows:Vec::new(),notice:String::new(),
            page:Page::Home,page_changed:Instant::now(),settings:false,since:None,metrics:Default::default(),last_sample:Instant::now(),history:VecDeque::new()}
    }
    fn start(&mut self){
        if !matches!(self.status,Status::Stopped|Status::Error){return;}
        self.notice.clear();
        match proxy::Service::start(self.events_tx.clone()){
            Ok(service)=>{self.service=Some(service);self.status=Status::Starting;self.metrics=Default::default();self.history.clear();self.last_sample=Instant::now();},
            Err(e)=>{self.status=Status::Error;self.notice=e.to_string();}
        }
    }
    fn stop_proxy(&mut self)->bool{
        if let Some(guard)=&mut self.system_proxy{
            if let Err(e)=guard.disable(){self.notice=format!("Не удалось восстановить системный прокси: {e}");return false;}
        }
        self.system_proxy=None;
        true
    }
    fn stop(&mut self){
        if !self.stop_proxy(){return;}
        if let Some(voice)=&self.voice {if let Err(e)=voice.stop(){self.notice=e.to_string();}else{self.voice_stopping=true;}}
        if let Some(service)=&self.service{service.stop();self.status=Status::Stopping;}
    }
    fn toggle_system(&mut self){
        if self.system_proxy.is_some(){self.stop_proxy();}
        else if self.status.running(){
            match platform::ProxyGuard::enable(){Ok(guard)=>self.system_proxy=Some(guard),Err(e)=>self.notice=e.to_string()}
        }
    }
    fn toggle_voice(&mut self,ctx:&egui::Context){
        if let Some(voice)=&self.voice{
            match voice.stop(){Ok(())=>self.voice_stopping=true,Err(e)=>self.notice=e.to_string()}
        }else if self.status.running()&&self.voice_available&&self.voice_pending.is_none(){
            let root=self.root.clone();let (tx,rx)=mpsc::channel();let ctx=ctx.clone();
            std::thread::spawn(move||{let _=tx.send(platform::Voice::start(&root));ctx.request_repaint();});
            self.voice_pending=Some(rx);
        }
    }
    fn poll(&mut self){
        while let Ok(event)=self.events_rx.try_recv(){
            match event{
                proxy::Event::Started=>{self.status=Status::Running;self.since=Some(Instant::now());},
                proxy::Event::Error(e)=>{self.status=Status::Error;self.notice=e;},
                proxy::Event::Stopped=>{if self.status!=Status::Error{self.status=Status::Stopped;}self.service=None;self.since=None;self.stop_proxy();
                    if let Some(voice)=&self.voice{let _=voice.stop();self.voice_stopping=true;}}
            }
        }
        if let Some(rx)=&self.voice_pending{
            match rx.try_recv(){
                Ok(Ok(voice))=>{self.voice_pending=None;if self.status.running(){self.voice=Some(voice);}else{let _=voice.stop();}},
                Ok(Err(e))=>{self.voice_pending=None;self.notice=format!("Модуль TUN: {e}");},
                Err(mpsc::TryRecvError::Disconnected)=>{self.voice_pending=None;self.notice="Не удалось запустить TUN.".into();},_=>{}
            }
        }
        if let Some(code)=self.voice.as_ref().and_then(|v|v.exit_code()){
            self.voice=None;self.voice_stopping=false;if code!=0{self.notice=format!("Помощник TUN завершился с кодом {code}.");}
        }
        if let Some(rx)=&self.diagnostic{
            match rx.try_recv(){Ok(rows)=>{self.rows=rows;self.diagnostic=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.diagnostic=None;self.notice="Диагностика прервана.".into();},_=>{}}
        }
        if self.last_sample.elapsed()>=Duration::from_secs(1){
            if let Some(service)=&self.service{
                let next=service.metrics.snapshot();
                self.history.push_back((next.rx.saturating_sub(self.metrics.rx),next.tx.saturating_sub(self.metrics.tx)));
                while self.history.len()>60{self.history.pop_front();}
                self.metrics=next;
            }
            self.last_sample=Instant::now();
        }
    }
    fn change_page(&mut self,page:Page){if self.page!=page{self.page=page;self.page_changed=Instant::now();}}
    fn header(&mut self,ui:&mut egui::Ui){
        ui.horizontal(|ui|{
            if let Some(logo)=&self.logo{
                ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::new(232.0,98.0)));
            }else{ui.label(RichText::new("Luminary Zapret").size(27.0).color(GOLD));}
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                if glass_button(ui,"Настройки",true,self.motion).clicked(){self.settings=true;}
                ui.add_space(12.0);
                ui.label(RichText::new(self.status.label()).color(self.status.color()).size(13.0));
                let (r,_)=ui.allocate_exact_size(Vec2::splat(10.0),egui::Sense::hover());ui.painter().circle_filled(r.center(),4.0,self.status.color());
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui|{
            if nav(ui,"Главная",self.page==Page::Home,self.motion).clicked(){self.change_page(Page::Home);}
            if nav(ui,"Диагностика",self.page==Page::Diagnostics,self.motion).clicked(){self.change_page(Page::Diagnostics);}
        });
    }
    fn home(&mut self,ui:&mut egui::Ui){
        let wide=ui.available_width()>=780.0;
        if wide{
            ui.columns(2,|cols|{self.status_card(&mut cols[0]);self.traffic_card(&mut cols[1]);});
        }else{self.status_card(ui);ui.add_space(14.0);self.traffic_card(ui);}
        ui.add_space(14.0);
        panel(ui,self.glass,|ui|{
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("Подключения").size(20.0).strong().color(TEXT));
            ui.add_space(12.0);
            let sys=self.system_proxy.is_some();
            if toggle_row(ui,"Прокси Windows","Использовать локальный адрес в системных настройках",sys,self.status.running()||sys,self.motion).clicked(){self.toggle_system();}
            ui.separator();
            let voice=self.voice.is_some()||self.voice_pending.is_some();
            let desc=if self.voice_pending.is_some(){"Ожидание разрешения администратора"}
                else if self.voice_stopping{"Остановка помощника…"}
                else if self.voice.is_some(){"Помощник работает · активность TUN не подтверждена"}
                else if self.voice_available{"Внешний модуль TUN для Discord"}
                else{"Не найдены компоненты в папке приложения"};
            let enabled=(self.status.running()&&self.voice_available&&self.voice_pending.is_none()&&!self.voice_stopping)||self.voice.is_some()&&!self.voice_stopping;
            if toggle_row(ui,"Голос и стрим Discord",desc,voice,enabled,self.motion).clicked(){self.toggle_voice(ui.ctx());}
            ui.separator();
            ui.horizontal(|ui|{
                ui.vertical(|ui|{ui.label(RichText::new("Discord").strong());ui.label(RichText::new("Запуск клиента через локальный прокси").color(MUTED).size(12.0));});
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if glass_button(ui,"Открыть Discord",self.status.running(),self.motion).clicked(){
                        match platform::launch_discord(&self.root,self.system_proxy.is_some()){Ok(())=>self.notice="Запрос запуска Discord отправлен. Если клиент уже открыт, закрой его через трей и повтори.".into(),Err(e)=>self.notice=e.to_string()}
                    }
                });
            });
        });
    }
    fn status_card(&mut self,ui:&mut egui::Ui){
        panel(ui,self.glass,|ui|{
            ui.set_min_height(210.0);
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui|{
                ui.vertical(|ui|{
                    ui.label(RichText::new("Локальный сервис").size(14.0).color(MUTED));
                    ui.label(RichText::new(self.status.label()).size(23.0).strong().color(self.status.color()));
                    let time=self.since.map(|s|{let elapsed=s.elapsed().as_secs();format!("{:02}:{:02}:{:02}",elapsed/3600,elapsed/60%60,elapsed%60)}).unwrap_or_else(||"—".into());
                    ui.label(RichText::new(time).size(14.0).color(MUTED));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    let running=self.status.running();let busy=matches!(self.status,Status::Starting|Status::Stopping);
                    if power(ui,running,busy,self.motion).clicked()&&!busy{if running{self.stop();}else{self.start();}}
                });
            });
            ui.add_space(18.0);
            ui.label(RichText::new("HTTP / SOCKS5").size(12.0).color(MUTED));
            ui.horizontal(|ui|{
                ui.label(RichText::new(proxy::ADDRESS).size(20.0).monospace().color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if glass_button(ui,"Копировать",true,self.motion).clicked(){ui.ctx().copy_text(proxy::ADDRESS.into());self.notice="Адрес скопирован.".into();}
                });
            });
            ui.add_space(12.0);
            ui.label(RichText::new("Запуск сервиса не подтверждает доступность сайтов.").size(12.0).color(MUTED));
        });
    }
    fn traffic_card(&self,ui:&mut egui::Ui){
        panel(ui,self.glass,|ui|{
            ui.set_min_height(210.0);
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("Трафик туннелей").size(20.0).strong());
            ui.add_space(8.0);
            ui.horizontal(|ui|{
                metric(ui,"Принято",&format_bytes(self.metrics.rx),GOLD);
                ui.add_space(14.0);metric(ui,"Отправлено",&format_bytes(self.metrics.tx),GREEN);
                ui.add_space(14.0);metric(ui,"Соединения",&self.metrics.active.to_string(),TEXT);
            });
            ui.add_space(10.0);
            chart(ui,&self.history);
            ui.add_space(6.0);
            ui.label(RichText::new("TCP CONNECT, SOCKS5 и UDP · интервал 1 с").color(MUTED).size(11.0));
        });
    }
    fn diagnostics(&mut self,ui:&mut egui::Ui){
        panel(ui,self.glass,|ui|{
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui|{
                ui.vertical(|ui|{ui.label(RichText::new("Диагностика сети").size(23.0).strong());ui.label(RichText::new("Сравнение HTTPS напрямую и через локальный сервис").color(MUTED));});
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if glass_button(ui,if self.diagnostic.is_some(){"Проверка…"}else{"Проверить"},self.diagnostic.is_none(),self.motion).clicked(){self.rows.clear();self.diagnostic=Some(diagnostics::start(self.status.running()));}
                });
            });
            ui.add_space(16.0);
            if self.diagnostic.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label("Проверяем TLS и HTTP…");});}
            else if self.rows.is_empty(){ui.label(RichText::new("Запусти проверку, чтобы получить реальные результаты.").color(MUTED));}
            for row in &self.rows{
                ui.separator();ui.horizontal(|ui|{
                    ui.vertical(|ui|{ui.label(RichText::new(&row.host).strong());ui.label(RichText::new(row.route).size(12.0).color(MUTED));});
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        ui.label(RichText::new(format!("{} мс",row.elapsed)).color(MUTED).size(12.0));
                        ui.label(RichText::new(&row.result).color(if row.success{GREEN}else{RED}));
                    });
                });
            }
            if !self.rows.is_empty(){
                ui.add_space(10.0);
                if glass_button(ui,"Копировать отчёт",true,self.motion).clicked(){
                    let text=self.rows.iter().map(|r|format!("{} • {}: {} ({} мс)",r.host,r.route,r.result,r.elapsed)).collect::<Vec<_>>().join("\n");ui.ctx().copy_text(text);
                }
            }
        });
    }
    fn settings(&mut self,ctx:&egui::Context){
        let response=egui::Modal::new(egui::Id::new("settings")).backdrop_color(Color32::from_black_alpha(120))
            .frame(egui::Frame::new().fill(Color32::from_rgb(34,37,43)).stroke(Stroke::new(1.0_f32,Color32::from_white_alpha(65))).corner_radius(24).inner_margin(22))
            .show(ctx,|ui|{
                ui.set_width(400.0);
                ui.horizontal(|ui|{ui.label(RichText::new("Настройки").size(25.0).strong());ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if glass_button(ui,"Готово",true,self.motion).clicked(){self.settings=false;}});});
                ui.add_space(12.0);
                if toggle_row(ui,"Стекло","Полупрозрачные поверхности и системный фон",self.glass,true,self.motion).clicked(){self.glass=!self.glass;}
                ui.separator();
                if toggle_row(ui,"Плавные анимации","Переходы и движение элементов",self.motion,true,self.motion).clicked(){self.motion=!self.motion;}
                ui.separator();
                ui.label(RichText::new("Папка приложения").strong());
                ui.label(RichText::new(self.root.display().to_string()).color(MUTED).size(12.0));
                ui.label(RichText::new(if self.backdrop{"Системный Acrylic доступен"}else{"Системное стекло недоступно · локальный материал"}).color(MUTED).size(12.0));
                ui.add_space(12.0);
                ui.label(RichText::new("Luminary Zapret 0.9.0 · Rust").color(GOLD).size(13.0));
            });
        if response.should_close(){self.settings=false;}
    }
}
impl eframe::App for App{
    fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
        self.poll();
        if let Some((path, started, requested))=&mut self.capture{
            if !*requested && started.elapsed()>=Duration::from_secs(2){
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                *requested=true;
            }
            if *requested{
                let image=ctx.input(|i|i.events.iter().find_map(|e|match e{
                    egui::Event::Screenshot{image,..}=>Some(image.clone()),_=>None,
                }));
                if let Some(image)=image{
                    let data:Vec<u8>=image.pixels.iter().flat_map(|p|p.to_srgba_unmultiplied()).collect();
                    if let Err(e)=image::save_buffer(path,&data,image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8){
                        eprintln!("Screenshot: {e}");
                    }
                    self.capture=None;
                }
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if ctx.input(|i|i.viewport().close_requested()) && !self.stop_proxy(){
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.service.is_some()||self.voice.is_some()||self.voice_pending.is_some()||self.diagnostic.is_some(){ctx.request_repaint_after(Duration::from_millis(150));}
        egui::CentralPanel::default().frame(egui::Frame::new().fill(if self.glass&&self.backdrop{Color32::from_black_alpha(45)}else{DARK}).inner_margin(24)).show(ctx,|ui|{
            self.header(ui);
            ui.add_space(14.0);
            let mut opacity=1.0;
            if self.motion{opacity=(self.page_changed.elapsed().as_secs_f32()/0.22).clamp(0.0,1.0);if opacity<1.0{ctx.request_repaint();}opacity=1.0-(1.0-opacity).powi(3);}
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
                ui.scope(|ui|{ui.set_opacity(opacity);match self.page{Page::Home=>self.home(ui),Page::Diagnostics=>self.diagnostics(ui)}});
                if !self.notice.is_empty(){ui.add_space(12.0);panel(ui,self.glass,|ui|{ui.horizontal_wrapped(|ui|{ui.label(RichText::new(&self.notice).color(GOLD));if ui.small_button("×").clicked(){self.notice.clear();}});});}
            });
        });
        if self.settings{self.settings(ctx);}
    }
    fn clear_color(&self,_:&egui::Visuals)->[f32;4]{if self.backdrop&&self.glass{[0.0,0.0,0.0,0.0]}else{[23.0/255.0,25.0/255.0,30.0/255.0,1.0]}}
    fn on_exit(&mut self,_:Option<&eframe::glow::Context>){self.stop();}
}
fn style(ctx:&egui::Context){
    let mut v=egui::Visuals::dark();v.override_text_color=Some(TEXT);v.panel_fill=DARK;v.window_fill=DARK;
    v.widgets.inactive.bg_fill=Color32::from_white_alpha(18);v.widgets.inactive.bg_stroke=Stroke::new(1.0_f32,Color32::from_white_alpha(36));v.widgets.inactive.corner_radius=CornerRadius::same(12);
    v.widgets.hovered.bg_fill=Color32::from_white_alpha(34);v.widgets.hovered.corner_radius=CornerRadius::same(12);
    v.widgets.active.bg_fill=Color32::from_white_alpha(50);v.widgets.active.corner_radius=CornerRadius::same(12);
    v.selection.bg_fill=Color32::from_rgb(100,82,52);ctx.set_visuals(v);
    ctx.style_mut(|s|{s.spacing.item_spacing=Vec2::new(9.0,9.0);s.spacing.interact_size.y=36.0;s.animation_time=0.16;});
}
fn panel<R>(ui:&mut egui::Ui,glass:bool,f:impl FnOnce(&mut egui::Ui)->R)->R{
    let response=egui::Frame::new().fill(if glass{Color32::from_white_alpha(15)}else{Color32::from_rgb(35,38,44)})
        .stroke(Stroke::new(1.0_f32,Color32::from_white_alpha(37))).corner_radius(22).inner_margin(18)
        .show(ui,f);
    let r=response.response.rect;
    ui.painter().line_segment([egui::pos2(r.left()+25.0,r.top()+1.0),egui::pos2(r.right()-25.0,r.top()+1.0)],Stroke::new(1.0_f32,Color32::from_white_alpha(36)));
    response.inner
}
fn anim(ui:&egui::Ui,id:egui::Id,target:bool,motion:bool)->f32{
    if motion{ui.ctx().animate_bool_with_time(id,target,0.18)}else if target{1.0}else{0.0}
}
fn glass_button(ui:&mut egui::Ui,label:&str,enabled:bool,motion:bool)->egui::Response{
    let width=(label.chars().count() as f32*7.5+30.0).max(82.0);
    let (r,response)=ui.allocate_exact_size(Vec2::new(width,38.0),if enabled{egui::Sense::click()}else{egui::Sense::hover()});
    let a=anim(ui,response.id,enabled&&response.hovered(),motion);
    ui.painter().rect_filled(r,14,Color32::from_white_alpha(if enabled{(17.0+a*26.0)as u8}else{8}));
    ui.painter().rect_stroke(r,14,Stroke::new(1.0_f32,Color32::from_white_alpha((35.0+a*35.0)as u8)),egui::StrokeKind::Inside);
    ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,label,FontId::proportional(14.0),if enabled{GOLD}else{MUTED.gamma_multiply(0.65)});
    response
}
fn nav(ui:&mut egui::Ui,label:&str,selected:bool,motion:bool)->egui::Response{
    let (r,response)=ui.allocate_exact_size(Vec2::new(label.chars().count() as f32*8.0+38.0,38.0),egui::Sense::click());
    let a=anim(ui,response.id,selected||response.hovered(),motion);
    ui.painter().rect_filled(r,14,Color32::from_white_alpha((8.0+21.0*a)as u8));
    if selected{ui.painter().rect_stroke(r,14,Stroke::new(1.0_f32,GOLD.gamma_multiply(0.55)),egui::StrokeKind::Inside);}
    ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,label,FontId::proportional(14.0),if selected{GOLD}else{TEXT});
    response
}
fn toggle_row(ui:&mut egui::Ui,title:&str,description:&str,value:bool,enabled:bool,motion:bool)->egui::Response{
    ui.horizontal(|ui|{
        ui.vertical(|ui|{ui.label(RichText::new(title).strong().size(15.0));ui.label(RichText::new(description).color(MUTED).size(12.0));});
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
            let (r,response)=ui.allocate_exact_size(Vec2::new(56.0,32.0),if enabled{egui::Sense::click()}else{egui::Sense::hover()});
            let t=anim(ui,response.id,value,motion);
            let fill=if enabled{Color32::from_white_alpha((25.0+t*38.0)as u8)}else{Color32::from_white_alpha(12)};
            ui.painter().rect_filled(r,16,fill);
            ui.painter().rect_stroke(r,16,Stroke::new(1.0_f32,if value{GOLD.gamma_multiply(0.55)}else{Color32::from_white_alpha(55)}),egui::StrokeKind::Inside);
            let x=egui::lerp(r.left()+16.0..=r.right()-16.0,t);
            ui.painter().circle_filled(egui::pos2(x,r.center().y),11.0,if value{GOLD}else{MUTED});
            response
        }).inner
    }).inner
}
fn power(ui:&mut egui::Ui,running:bool,busy:bool,motion:bool)->egui::Response{
    let (r,response)=ui.allocate_exact_size(Vec2::splat(92.0),if busy{egui::Sense::hover()}else{egui::Sense::click()});
    let h=anim(ui,response.id,response.hovered()&&!busy,motion);let t=anim(ui,response.id.with("state"),running,motion);
    let radius=42.0+h*3.0;let c=r.center();
    ui.painter().circle_filled(c,radius,Color32::from_white_alpha((18.0+t*14.0+h*12.0)as u8));
    ui.painter().circle_stroke(c,radius,Stroke::new(1.3_f32,if running{GREEN}else{GOLD}));
    ui.painter().circle_stroke(c,radius-6.0,Stroke::new(1.0_f32,Color32::from_white_alpha(30)));
    let color=if running{GREEN}else{GOLD};
    let pts=(0..=40).map(|i|{let angle=-0.95+std::f32::consts::TAU*0.69*i as f32/40.0; c+egui::vec2(angle.cos()*17.0,angle.sin()*17.0)}).collect::<Vec<_>>();
    ui.painter().add(egui::Shape::line(pts,Stroke::new(2.4_f32,color)));
    ui.painter().line_segment([c-egui::vec2(0.0,23.0),c-egui::vec2(0.0,5.0)],Stroke::new(2.7_f32,color));
    if busy{ui.painter().text(c+egui::vec2(0.0,27.0),egui::Align2::CENTER_CENTER,"…",FontId::proportional(16.0),GOLD);}
    response.on_hover_text(if running{"Остановить"}else{"Запустить"})
}
fn metric(ui:&mut egui::Ui,label:&str,value:&str,color:Color32){ui.vertical(|ui|{ui.label(RichText::new(label).size(12.0).color(MUTED));ui.label(RichText::new(value).size(18.0).strong().color(color));});}
fn format_bytes(v:u64)->String{if v>=1024*1024{format!("{:.1} МиБ",v as f64/1048576.0)}else if v>=1024{format!("{:.1} КиБ",v as f64/1024.0)}else{format!("{v} Б")}}
fn chart(ui:&mut egui::Ui,points:&VecDeque<(u64,u64)>){
    let (r,_)=ui.allocate_exact_size(Vec2::new(ui.available_width(),71.0),egui::Sense::hover());
    let p=ui.painter();
    for y in [0.0,0.5,1.0]{let y=egui::lerp(r.top()..=r.bottom(),y);p.line_segment([egui::pos2(r.left(),y),egui::pos2(r.right(),y)],Stroke::new(1.0_f32,Color32::from_white_alpha(21)));}
    if points.len()<2{p.text(r.center(),egui::Align2::CENTER_CENTER,"Ожидание данных",FontId::proportional(12.0),MUTED);return;}
    let max=points.iter().map(|(a,b)|(*a).max(*b)).max().unwrap_or(1).max(1)as f32;
    for (index,color) in [(0,GOLD),(1,GREEN)]{
        let ps=points.iter().enumerate().map(|(i,(a,b))|egui::pos2(egui::lerp(r.left()..=r.right(),i as f32/(points.len()-1)as f32),r.bottom()-r.height()*(if index==0{*a}else{*b})as f32/max)).collect::<Vec<_>>();
        p.add(egui::Shape::line(ps,Stroke::new(1.8_f32,color)));
    }
}
