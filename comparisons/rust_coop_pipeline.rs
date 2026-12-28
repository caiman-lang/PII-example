// Single-thread cooperative state-machine Rust reference (apples-to-apples scheduling model
// with Caiman single-shard Riverflows and Go GOMAXPROCS=1: zero OS-thread futex wakeups).
// Build: rustc -C opt-level=2 -C strip=symbols comparisons/rust_coop_pipeline.rs -o /tmp/rust_coop_pipeline
use std::collections::VecDeque;
use std::env;

#[derive(Clone)]
struct ClassifiedStr(&'static str);

#[derive(Clone, Copy)]
struct RevealEntry {
    principal: i64,
    _kind: i64,
    object: i64,
    reason: i64,
}

impl ClassifiedStr {
    #[inline]
    fn same(&self, other: &ClassifiedStr) -> bool {
        self.0 == other.0
    }
    #[inline]
    fn reveal(
        &self,
        audit_q: &mut VecDeque<RevealEntry>,
        cap: usize,
        principal: i64,
        kind: i64,
        object: i64,
        reason: i64,
    ) -> Result<&'static str, ()> {
        if audit_q.len() >= cap {
            return Err(());
        }
        audit_q.push_back(RevealEntry {
            principal,
            _kind: kind,
            object,
            reason,
        });
        Ok(self.0)
    }
}

struct TxEvent {
    tx_id: i64,
    cents: i64,
    iban: ClassifiedStr,
}

fn main() {
    let total_ops: i64 = env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(100_000);
    let expected_approved = total_ops - (total_ops / 10);
    let cap = 64usize;

    let mut raw_q: VecDeque<TxEvent> = VecDeque::with_capacity(cap);
    let mut app_q: VecDeque<TxEvent> = VecDeque::with_capacity(cap);
    let mut aud_q: VecDeque<RevealEntry> = VecDeque::with_capacity(cap);

    let sample_a = ClassifiedStr("DE89370400440532013000");
    let sample_b = ClassifiedStr("NL91ABNA0417164300");
    let blocked = ClassifiedStr("XX00999900001111222233");
    let watchlist = ClassifiedStr("XX00999900001111222233");

    let mut next_ingest = 1i64;
    let mut risk_seen = 0i64;
    let mut risk_sentinel_sent = false;
    let mut approved = 0i64;
    let mut flagged = 0i64;
    let mut settle_done = false;
    let mut settled = 0i64;
    let mut total_cents = 0i64;
    let mut wire_bytes = 0i64;
    let mut audited = 0i64;
    let mut audit_digest = 0i64;

    while !settle_done || audited < expected_approved {
        while next_ingest <= total_ops && raw_q.len() < cap {
            let i = next_ingest;
            let iban = if i % 10 == 0 {
                blocked.clone()
            } else if i % 2 == 0 {
                sample_a.clone()
            } else {
                sample_b.clone()
            };
            raw_q.push_back(TxEvent {
                tx_id: i,
                cents: 100 + (i % 900),
                iban,
            });
            next_ingest += 1;
        }
        while risk_seen < total_ops && app_q.len() < cap {
            if let Some(ev) = raw_q.pop_front() {
                risk_seen += 1;
                if ev.iban.same(&watchlist) {
                    flagged += 1;
                } else {
                    app_q.push_back(ev);
                    approved += 1;
                }
            } else {
                break;
            }
        }
        if risk_seen == total_ops && !risk_sentinel_sent && app_q.len() < cap {
            app_q.push_back(TxEvent {
                tx_id: 0,
                cents: 0,
                iban: ClassifiedStr(""),
            });
            risk_sentinel_sent = true;
        }
        while !settle_done && aud_q.len() < cap {
            if let Some(ev) = app_q.pop_front() {
                if ev.tx_id == 0 {
                    settle_done = true;
                    break;
                }
                if let Ok(raw_iban) = ev.iban.reveal(&mut aud_q, cap, 801, 1, ev.tx_id, 20) {
                    wire_bytes += raw_iban.len() as i64;
                    total_cents += ev.cents;
                    settled += 1;
                } else {
                    settle_done = true;
                    break;
                }
            } else {
                break;
            }
        }
        while let Some(e) = aud_q.pop_front() {
            audit_digest = (audit_digest + e.principal + e.object + e.reason) % 1_000_000_007;
            audited += 1;
        }
    }

    println!(
        "[RIVERFLOWS-OK] ingested={} approved={} flagged={} settled={} audited_1to1={} cents={} wire_bytes={} audit_digest={}",
        total_ops, approved, flagged, settled, audited, total_cents, wire_bytes, audit_digest
    );
}
