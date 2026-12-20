use eframe::egui;
use luminary_zapret::transport::ProbeTunnel;
use reqwest::{redirect::Policy, Client, ClientBuilder};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

pub const SITES: [(&str, &str); 4] = [
    ("YouTube", "https://www.youtube.com/"),
    ("Instagram", "https://www.instagram.com/"),
    ("Discord", "https://discord.com/api/v10/gateway"),
    ("Example.com", "https://example.com/"),
];

#[derive(Clone, Debug)]
pub struct Sample {
    pub status: Option<u16>,
    pub error: &'static str,
    pub ms: u128,
}

impl Sample {
    pub fn label(&self) -> String {
        match self.status {
            Some(code) => format!("HTTP {code}"),
            None => self.error.to_owned(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SiteResult {
    pub index: usize,
    pub direct: Sample,
    pub via: Sample,
    pub fragmented: u64,
    pub unchanged: u64,
}

pub enum Event {
    Ready,
    Sample(SiteResult),
    Finished,
    Cancelled,
    Failed(&'static str),
}

pub struct Job {
    pub events: Receiver<Event>,
    pub cancel: Option<oneshot::Sender<()>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}

fn client_builder() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .user_agent("Luminary-Zapret-Desktop/0.1")
}

async fn check(client: &Client, url: &str) -> Sample {
    let now = Instant::now();
    let (status, error) = match client.get(url).send().await {
        Ok(response) => (Some(response.status().as_u16()), ""),
        Err(error) if error.is_timeout() => (None, "Тайм-аут"),
        Err(error) if error.is_connect() => (None, "Соединение / TLS"),
        Err(_) => (None, "Ошибка запроса"),
    };
    Sample {
        status,
        error,
        ms: now.elapsed().as_millis(),
    }
}

pub fn launch(ctx: egui::Context) -> Result<Job, &'static str> {
    let (tx, events) = mpsc::channel();
    let (cancel, mut cancel_rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("zapret-diagnostic".to_owned())
        .spawn(move || {
            let send = |event| {
                let sent = tx.send(event).is_ok();
                ctx.request_repaint();
                sent
            };
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(_) => {
                    send(Event::Failed("Не удалось запустить сетевой worker"));
                    return;
                }
            };
            let result = runtime.block_on(async {
                let direct = client_builder()
                    .build()
                    .map_err(|_| "Не удалось создать HTTPS-клиент")?;
                let tunnel = ProbeTunnel::start()
                    .await
                    .map_err(|_| "Не удалось запустить локальный транспорт")?;
                let via = client_builder()
                    .proxy(
                        tunnel
                            .proxy()
                            .map_err(|_| "Ошибка конфигурации транспорта")?,
                    )
                    .build()
                    .map_err(|_| "Не удалось создать клиент транспорта")?;
                send(Event::Ready);
                let mut cancelled = false;
                for (index, (_, url)) in SITES.iter().enumerate() {
                    let before = tunnel.counters();
                    let samples = tokio::select! {
                        _ = &mut cancel_rx => None,
                        samples = async { tokio::join!(check(&direct, url), check(&via, url)) } => Some(samples),
                    };
                    if let Some((direct, via)) = samples {
                        let after = tunnel.counters();
                        if !send(Event::Sample(SiteResult {
                            index,
                            direct,
                            via,
                            fragmented: after.fragmented - before.fragmented,
                            unchanged: after.unchanged - before.unchanged,
                        })) {
                            cancelled = true;
                            break;
                        }
                    } else {
                        cancelled = true;
                        break;
                    }
                }
                drop(via);
                tunnel
                    .stop()
                    .await
                    .map_err(|_| "Не удалось подтвердить остановку транспорта")?;
                Ok::<_, &'static str>(cancelled)
            });
            runtime.shutdown_timeout(Duration::from_secs(2));
            match result {
                Ok(true) => {
                    send(Event::Cancelled);
                }
                Ok(false) => {
                    send(Event::Finished);
                }
                Err(message) => {
                    send(Event::Failed(message));
                }
            }
        })
        .map_err(|_| "Не удалось создать поток диагностики")?;
    Ok(Job {
        events,
        cancel: Some(cancel),
    })
}
