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
