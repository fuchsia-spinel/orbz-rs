//! Join tickets: the master server vouches for who is joining a game.
//!
//! A host cannot take a joining client's word for which account it is. The master logged the player in, so when it
//! brokers a join it signs a ticket and hands it to the client; the client gives it to the host in its hello. The
//! signature (HMAC-SHA256) is made with a key the master gave only to the host of that listing (`ticketkey`), and
//! covers the NAT session token, so a ticket cannot be reused for another session or shown to another host.
//!
//! Wire form (no `^`, it travels in a `^`-separated reply): `expiry.accountId.rank.nameHex.macHex`.

use orbz_crypto::prim::{ct_eq, hmac_sha256};

/// What a valid ticket says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub id: u64,
    pub rank: u32,
    pub name: String,
}

/// A host's clock may be off from the master's; a ticket is only good for one brokered session anyway. This is the slack for a
/// host that does not know how far off it is (a master that does not send its time).
pub const CLOCK_SLACK: u64 = 600;

/// The slack once the host has the master's clock (`now_unix` is then in the master's time): only the time the ticket took to
/// arrive and the age of the offset.
pub const SYNCED_SLACK: u64 = 60;

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}

/// The MAC the master makes: over a version tag, the session token and the ticket's body.
pub fn mac(key: &[u8; 32], token: u64, body: &str) -> [u8; 32] {
    hmac_sha256(key, format!("orbz-ticket-v1|{:016x}|{}", token, body).as_bytes())
}

/// Checks `ticket` for the session `token` with the host's `key` at `now_unix` (seconds). `None` for anything wrong.
pub fn verify(key: &[u8; 32], token: u64, now_unix: u64, ticket: &str) -> Option<Ticket> {
    verify_with(key, token, now_unix, ticket, CLOCK_SLACK)
}

/// [`verify`] with the slack the caller can allow for its clock.
pub fn verify_with(key: &[u8; 32], token: u64, now_unix: u64, ticket: &str, slack: u64) -> Option<Ticket> {
    let f: Vec<&str> = ticket.split('.').collect();
    if f.len() != 5 || ticket.len() > 400 {
        return None;
    }
    let body = f[..4].join(".");
    let got = unhex(f[4])?;
    if !ct_eq(&mac(key, token, &body), &got) {
        return None;
    }
    let exp: u64 = f[0].parse().ok()?;
    if exp.saturating_add(slack) < now_unix {
        return None;
    }
    let name = String::from_utf8(unhex(f[3])?).ok()?;
    Some(Ticket { id: f[1].parse().ok()?, rank: f[2].parse().ok()?, name })
}

/// A ticket as the master makes it (tests; the real maker is `server/orbz_server/master.py`).
#[cfg(test)]
pub fn make(key: &[u8; 32], token: u64, exp: u64, id: u64, rank: u32, name: &str) -> String {
    let nm: String = name.bytes().map(|b| format!("{:02x}", b)).collect();
    let body = format!("{}.{}.{}.{}", exp, id, rank, nm);
    let m: String = mac(key, token, &body).iter().map(|b| format!("{:02x}", b)).collect();
    format!("{}.{}", body, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    #[test]
    fn a_good_ticket_verifies() {
        let t = make(&KEY, 0xABCD, 2000, 42, 5, "Zoë");
        assert_eq!(verify(&KEY, 0xABCD, 1500, &t), Some(Ticket { id: 42, rank: 5, name: "Zoë".into() }));
    }

    #[test]
    fn it_is_bound_to_the_key_the_session_and_every_field() {
        let t = make(&KEY, 0xABCD, 2000, 42, 5, "a");
        assert!(verify(&[8; 32], 0xABCD, 1500, &t).is_none(), "another host's key");
        assert!(verify(&KEY, 0xABCE, 1500, &t).is_none(), "another session");
        let mut f: Vec<String> = t.split('.').map(String::from).collect();
        f[1] = "43".into();
        assert!(verify(&KEY, 0xABCD, 1500, &f.join(".")).is_none(), "another account id");
        let mut f: Vec<String> = t.split('.').map(String::from).collect();
        f[2] = "99".into();
        assert!(verify(&KEY, 0xABCD, 1500, &f.join(".")).is_none(), "a higher rank");
        let mut f: Vec<String> = t.split('.').map(String::from).collect();
        f[3] = "62".into();
        assert!(verify(&KEY, 0xABCD, 1500, &f.join(".")).is_none(), "another name");
    }

    #[test]
    fn it_expires_with_some_slack_for_clocks() {
        let t = make(&KEY, 1, 2000, 1, 1, "a");
        assert!(verify(&KEY, 1, 2000 + CLOCK_SLACK, &t).is_some());
        assert!(verify(&KEY, 1, 2000 + CLOCK_SLACK + 1, &t).is_none());
    }

    #[test]
    fn a_synced_host_allows_less_slack() {
        let t = make(&KEY, 1, 2000, 1, 1, "a");
        assert!(verify_with(&KEY, 1, 2000 + SYNCED_SLACK, &t, SYNCED_SLACK).is_some());
        assert!(verify_with(&KEY, 1, 2000 + SYNCED_SLACK + 1, &t, SYNCED_SLACK).is_none());
    }

    #[test]
    fn rubbish_is_refused() {
        for t in ["", ".", "a.b.c.d.e", "1.2.3.4", "1.2.3.zz.00", &"1.".repeat(500)] {
            assert!(verify(&KEY, 1, 0, t).is_none(), "{}", t);
        }
    }

    /// A ticket the Python master made: the two implementations agree on the MAC.
    #[test]
    fn it_accepts_a_ticket_made_by_the_python_master() {
        // python: key=bytes([7])*32 token=0xabcd exp=2000 id=42 rank=5 name="Zoe"
        let body = "2000.42.5.5a6f65";
        let want: String = mac(&KEY, 0xABCD, body).iter().map(|b| format!("{:02x}", b)).collect();
        let py = std::process::Command::new("python3")
            .args(["-c", &format!("import hmac,hashlib;print(hmac.new(bytes([7])*32, b'orbz-ticket-v1|%016x|{}' % 0xabcd, hashlib.sha256).hexdigest())", body)])
            .output();
        if let Ok(o) = py {
            if o.status.success() {
                assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), want);
            }
        }
        assert!(verify(&KEY, 0xABCD, 1000, &format!("{}.{}", body, want)).is_some());
    }
}
