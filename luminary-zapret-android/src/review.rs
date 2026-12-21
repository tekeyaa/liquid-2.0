use std::net::IpAddr;

pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a,b,c,_] = v.octets();
            !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_documentation()
                || a == 0 || a >= 224 || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (18..=19).contains(&b))
                || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99))))
        }
        IpAddr::V6(v) => {
            let [a,b,..] = v.segments();
            (0x2000..=0x3fff).contains(&a) && a != 0x2002
                && !(a == 0x2001 && (b < 512 || b == 0xdb8)) && !(a == 0x3fff && b < 4096)
        }
    }
}

pub fn mp4(data:&[u8]) -> bool {
    data.len() == 65536 && &data[4..8] == b"ftyp"
        && (16..=65536).contains(&u32::from_be_bytes(data[..4].try_into().unwrap()))
}

pub fn reuse(previous: Option<i64>, current: Option<i64>, seconds:u64) -> bool {
    matches!(current,Some(n) if n != 0) && previous == current && seconds < 300
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_private_destinations() {
        for ip in ["127.0.0.1","169.254.169.254","10.0.0.1","::1","::ffff:127.0.0.1","fe80::1"] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("1.1.1.1".parse().unwrap()));
    }
    #[test]
    fn media_requires_complete_prefix() {
        let mut bytes=vec![0;65536];
        assert!(!mp4(&bytes));
        bytes[..8].copy_from_slice(b"\0\0\0\x18ftyp");
        assert!(mp4(&bytes));
        assert!(!mp4(&bytes[..100]));
    }
    #[test]
    fn only_recent_same_network() {
        assert!(reuse(Some(1),Some(1),299));
        assert!(!reuse(Some(1),Some(1),300));
        assert!(!reuse(Some(1),Some(2),1));
        assert!(!reuse(None,None,1));
        assert!(!reuse(Some(0),Some(0),1));
    }
}

pub const LIMIT: usize = 65536;

#[derive(Default)]
pub struct Transfer {
    pub data: Vec<u8>,
    identity: Option<(String, u64)>,
}

impl Transfer {
    pub fn offset(&mut self) -> usize {
        if self.identity.is_none() {
            self.data.clear();
        }
        self.data.len()
    }

    pub fn tag(&self) -> Option<&str> {
        self.identity.as_ref().map(|(tag, _)| tag.as_str())
    }

    pub fn accept(&mut self, status: u16, range: &str, tag: &str) -> bool {
        if status == 200 {
            self.data.clear();
            self.identity = None;
            return true;
        }
        if status != 206 { return false; }
        let expected = format!("bytes {}-{}/", self.data.len(),self.end());
        let Some(total) = range.strip_prefix(&expected).and_then(|v| v.parse::<u64>().ok()) else {
            return false;
        };
        if total < LIMIT as u64 { return false; }
        if let Some((prior, size)) = &self.identity {
            return tag == prior && total == *size;
        }
        if !self.data.is_empty() { return false; }
        if tag.len() >= 2 && tag.starts_with('"') && tag.ends_with('"')
            && tag.as_bytes()[1..tag.len()-1].iter().all(|b| (33..=126).contains(b) && *b != 34) {
            self.identity = Some((tag.to_owned(), total));
        }
        true
    }
}

#[cfg(test)]
mod recovery {
    use super::*;
    #[test]
    fn resumes_only_identical_bytes() {
        let mut t = Transfer::default();
        let tag = "\"v1\"";
        assert!(t.accept(206,"bytes 0-65535/70000",tag));
        t.data.extend([1,2,3]);
        assert_eq!(t.offset(),3);
        assert_eq!(t.tag(),Some(tag));
        assert!(!t.accept(206,"bytes 0-65535/70000",tag));
        assert!(!t.accept(206,"bytes 3-16386/70001",tag));
        assert!(!t.accept(206,"bytes 3-16386/70000","\"v2\""));
        assert!(!t.accept(206,"bytes 3-65535/70000",tag));
        assert!(t.accept(206,"bytes 3-16386/70000",tag));
        assert!(t.accept(200,"",""));
        assert!(t.data.is_empty());
    }
    #[test]
    fn weak_validator_requires_restart() {
        let mut t = Transfer::default();
        assert!(t.accept(206,"bytes 0-65535/70000","W/\"v1\""));
        t.data.push(1);
        assert_eq!(t.offset(),0);
        assert!(!t.accept(429,"",""));
        assert!(!t.accept(206,"bytes 0-65535/15",""));
    }
}

impl Transfer {
    pub fn end(&self) -> usize {
        if self.data.is_empty() || self.tag().is_none() {
            LIMIT-1
        } else {
            (self.data.len()+16384).min(LIMIT)-1
        }
    }

    pub fn can_continue(&self, completed: usize, before: usize) -> bool {
        self.data.len() < LIMIT && (completed < 3 ||
            (completed < 6 && self.tag().is_some() && self.data.len() > before))
    }
}

#[cfg(test)]
mod field_test {
    use super::*;
    #[test]
    fn mobile_trace_can_finish_last_8082_bytes() {
        let mut t = Transfer::default();
        let mut fixture = vec![42; LIMIT];
        fixture[..8].copy_from_slice(b"\0\0\0\x18ftyp");
        for (i, end) in [19154,35538,51922,57454,65536].into_iter().enumerate() {
            let start = t.offset();
            let last = t.end();
            assert!(end <= last+1);
            assert!(t.accept(206,&format!("bytes {start}-{last}/90000"),"\"v1\""));
            if i == 4 { assert_eq!(end-start,8082); }
            t.data.extend_from_slice(&fixture[start..end]);
            assert_eq!(t.can_continue(i+1,start),end < LIMIT);
        }
        assert_eq!(t.data,fixture);
        assert!(mp4(&t.data));
    }
    #[test]
    fn no_extra_attempt_without_progress_or_validator() {
        let mut t = Transfer::default();
        t.data.push(1);
        assert!(!t.can_continue(3,0));
        t.offset();
        assert!(t.accept(206,"bytes 0-65535/90000","\"v1\""));
        t.data.push(1);
        assert!(!t.can_continue(3,1));
        assert!(!t.can_continue(6,0));
    }
}
