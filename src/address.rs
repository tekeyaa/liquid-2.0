// Address bar parsing is independent of the web engine.
use url::Url;

pub const HOME: &str = "about:blank";

pub fn is_http(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.host().is_some()
        && url.username().is_empty() && url.password().is_none()
}

pub fn resolve(input: &str) -> Result<Url, &'static str> {
    let input = input.trim();
    if input.len() > 8192 { return Err("Address is too long."); }
    if input.is_empty() {
        return Err("Enter an address or search query.");
    }
    if input == HOME {
        return Ok(Url::parse(HOME).unwrap());
    }
    let lower = input.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = Url::parse(input).map_err(|_| "Invalid HTTP(S) address.")?;
        return is_http(&url).then_some(url).ok_or("Invalid host or embedded credentials.");
    }
    // Never interpret another explicit scheme as a website or execute it.
    if lower.contains("://")
        || ["javascript:", "data:", "file:", "about:", "mailto:"]
            .iter().any(|prefix| lower.starts_with(prefix))
    {
        return Err("Only HTTP, HTTPS and about:blank can be opened from the address bar.");
    }
    let host = input.split(['/','?','#']).next().unwrap_or_default();
    if !input.chars().any(char::is_whitespace) &&
        (host.contains('.') || host == "localhost" || host.starts_with("localhost:") || host.starts_with('['))
    {
        let url = Url::parse(&format!("https://{input}")).map_err(|_| "Invalid site address.")?;
        if is_http(&url) {
            return Ok(url);
        }
        return Err("Invalid host or embedded credentials.");
    }
    let mut search = Url::parse("https://duckduckgo.com/").unwrap();
    search.query_pairs_mut().append_pair("q", input);
    Ok(search)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn address_defaults_to_https() {
        assert_eq!(resolve("example.org/docs").unwrap().as_str(), "https://example.org/docs");
        assert_eq!(resolve("http://localhost:8000").unwrap().port(), Some(8000));
    }
    #[test]
    fn search_encodes_unicode_and_ampersands() {
        let url = resolve("Rust & Servo браузер").unwrap();
        assert_eq!(url.host_str(), Some("duckduckgo.com"));
        assert_eq!(url.query_pairs().next().unwrap().1, "Rust & Servo браузер");
    }
    #[test]
    fn rejects_non_web_navigation() {
        for unsafe_input in ["https://user:password@example.org/", "user:password@example.org", "javascript:alert(1)", "file:///etc/passwd", "ftp://example.org", "data:text/html,test", ""] {
            assert!(resolve(unsafe_input).is_err());
        }
    }
}
