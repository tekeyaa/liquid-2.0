use std::{sync::mpsc,time::{Duration,Instant}};
#[derive(Clone, Debug)]
pub struct ResultRow{pub host:String,pub route:&'static str,pub result:String,pub elapsed:u128,pub success:bool}
pub fn start(use_proxy:bool)->mpsc::Receiver<Vec<ResultRow>>{
    let (tx,rx)=mpsc::channel();
    std::thread::spawn(move||{
        let runtime=tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let rows=match runtime{Ok(rt)=>rt.block_on(run(use_proxy)),Err(e)=>vec![ResultRow{host:"Среда выполнения".into(),route:"Локально",result:e.to_string(),elapsed:0,success:false}]};
        let _=tx.send(rows);
    });rx
}
async fn run(use_proxy:bool)->Vec<ResultRow>{
    let mut tasks=tokio::task::JoinSet::new();
    for host in ["discord.com","updates.discord.com","gateway.discord.gg"]{
        for proxy in [false,true]{
            if proxy&&!use_proxy{continue;}
            tasks.spawn(async move{
                let start=Instant::now();
                let mut builder=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(18)).redirect(reqwest::redirect::Policy::none());
                if proxy{ match reqwest::Proxy::all(format!("http://{}",crate::proxy::ADDRESS)){Ok(p)=>builder=builder.proxy(p),Err(e)=>return row(host,proxy,e.to_string(),start,false)} }
                let client=match builder.build(){Ok(c)=>c,Err(e)=>return row(host,proxy,e.to_string(),start,false)};
                match client.get(format!("https://{host}/")).send().await {
                    Ok(r)=>row(host,proxy,format!("HTTP {} • TLS проверен",r.status().as_u16()),start,true),
                    Err(e)=>row(host,proxy,if e.is_timeout(){"Истекло время ожидания".into()}else if e.is_connect(){"Не установлено соединение (DNS/TCP/TLS)".into()}else{"Ошибка HTTP".into()},start,false)
                }
            });
        }
    }
    let mut rows=Vec::new();while let Some(r)=tasks.join_next().await{if let Ok(r)=r{rows.push(r);}}
    rows.sort_by(|a,b|a.host.cmp(&b.host).then(a.route.cmp(b.route)));rows
}
fn row(host:&str,proxy:bool,result:String,start:Instant,success:bool)->ResultRow{
    ResultRow{host:host.into(),route:if proxy{"Luminary"}else{"Напрямую"},result,elapsed:start.elapsed().as_millis(),success}
}
