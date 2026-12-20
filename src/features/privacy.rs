//! A private session gets its own Servo process and never loads the normal profile.
use std::io;

pub const FLAG: &str = "--private";

pub fn launch() -> io::Result<()> {
    std::process::Command::new(std::env::current_exe()?)
        .arg(FLAG)
        .spawn()?;
    Ok(())
}

pub fn engine_options() -> servo::Opts {
    servo::Opts {
        config_dir: None,
        temporary_storage: true,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_engine_uses_temporary_storage_and_tls_checks() {
        let options = engine_options();
        assert!(options.temporary_storage);
        assert!(options.config_dir.is_none());
        assert!(!options.ignore_certificate_errors);
    }
}
