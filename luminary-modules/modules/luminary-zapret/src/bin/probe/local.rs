use luminary_zapret::transport::{ProbeTunnel, TlsProfile};
use std::io::{self, IsTerminal};
use std::time::Duration;

#[cfg(windows)]
fn browser(port: u16) -> io::Result<()> {
    use std::path::PathBuf;
    use std::process::Command;

    let edge = ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join(r"Microsoft\Edge\Application\msedge.exe"))
        .find(|path| path.is_file())
        .ok_or_else(|| io::Error::other("Edge not found"))?;
    let profile = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("No profile directory"))?,
    )
    .join("Luminary")
    .join(format!("Test-{port}"));
    Command::new(edge)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--proxy-server=http://127.0.0.1:{port}"))
        .args([
            "--no-first-run",
            "--inprivate",
            "https://www.youtube.com/",
            "https://www.instagram.com/",
            "https://discord.com/app",
        ])
        .spawn()?;
    Ok(())
}

pub async fn run() -> io::Result<()> {
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        return Err(io::Error::other("Open in an interactive terminal"));
    }
    let proxy = ProbeTunnel::start_with_profile(TlsProfile::Local).await?;
    let addr = proxy.endpoint();
    let (user, secret) = proxy.credentials();
    println!("Luminary Local 0.5.0 | HTTPS CONNECT | {addr}");
    println!("Enter these only in the proxy prompt for {addr}.");
    println!("Username: {user}\nPassword: {secret}");
    println!("Do not share this window. Press Enter to stop.");
    #[cfg(windows)]
    println!("Type edge and press Enter to launch an isolated Edge profile.");
    let (send, mut recv) = tokio::sync::mpsc::channel(1);
    std::thread::spawn(move || loop {
        let mut line = String::new();
        if !matches!(io::stdin().read_line(&mut line), Ok(n) if n > 0) {
            break;
        }
        if send.blocking_send(line).is_err() {
            break;
        }
    });
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut previous = 0;
    loop {
        tokio::select! {
            line = recv.recv() => {
                let Some(line) = line else { break };
                if line.trim().is_empty() { break; }
                #[cfg(windows)]
                if line.trim() == "edge" {
                    if let Err(error) = browser(addr.port()) {
                        eprintln!("Edge: {error}");
                    }
                }
            }
            _ = tick.tick() => {
                if !proxy.running() {
                    return Err(io::Error::other("Listener stopped unexpectedly"));
                }
                let stats = proxy.counters();
                let count = stats.fragmented + stats.unchanged;
                if count != previous {
                    println!("TLS connections forwarded: {count}");
                    previous = count;
                }
            }
        }
    }
    proxy.stop().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[tokio::test]
    async fn external_client_reads_page_and_listener_closes() {
        if std::env::var_os("GITHUB_ACTIONS").is_none() {
            return;
        }
        let proxy = ProbeTunnel::start_with_profile(TlsProfile::Local)
            .await
            .unwrap();
        let addr = proxy.endpoint();
        let (user, secret) = proxy.credentials();
        let config = format!("proxy-user = \"{user}:{secret}\"\n");
        let body = tokio::task::spawn_blocking(move || {
            let mut child = Command::new("curl")
                .args(["-q", "--config", "-", "--proxy"])
                .arg(format!("http://{addr}"))
                .args(["--noproxy", "invalid.test", "--max-time", "20", "--fail"])
                .arg("https://example.com/")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(config.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap()
        })
        .await
        .unwrap();
        assert!(body.contains("Example Domain"));
        assert!(proxy.counters().fragmented > 0);
        proxy.stop().await.unwrap();
        assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    }
}
