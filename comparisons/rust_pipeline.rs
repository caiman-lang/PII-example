// Idiomatic Rust std equivalent of `riverflows/pipeline.cm`:
// 4 concurrent stages connected by bounded `sync_channel(64)` queues + custom `ClassifiedStr` newtype.
// Build: rustc -C opt-level=2 -C strip=symbols comparisons/rust_pipeline.rs -o /tmp/rust_pipeline
use std::env;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread;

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
    fn same(&self, other: &ClassifiedStr) -> bool {
        self.0 == other.0
    }
    fn reveal(
        &self,
        audit: &SyncSender<RevealEntry>,
        principal: i64,
        kind: i64,
        object: i64,
        reason: i64,
    ) -> Result<&'static str, ()> {
        audit
            .send(RevealEntry {
                principal,
                _kind: kind,
                object,
                reason,
            })
            .map_err(|_| ())?;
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

    let (raw_tx, raw_rx) = sync_channel::<TxEvent>(64);
    let (app_tx, app_rx) = sync_channel::<TxEvent>(64);
    let (aud_tx, aud_rx) = sync_channel::<RevealEntry>(64);

    let h_ingest = thread::spawn(move || {
        let sample_a = ClassifiedStr("DE89370400440532013000");
        let sample_b = ClassifiedStr("NL91ABNA0417164300");
        let blocked = ClassifiedStr("XX00999900001111222233");
        for i in 1..=total_ops {
            let pick = i % 10;
            let iban = if pick == 0 {
                blocked.clone()
            } else if i % 2 == 0 {
                sample_a.clone()
            } else {
                sample_b.clone()
            };
            raw_tx
                .send(TxEvent {
                    tx_id: i,
                    cents: 100 + (i % 900),
                    iban,
                })
                .unwrap();
        }
    });

    let h_risk = thread::spawn(move || {
        let watchlist = ClassifiedStr("XX00999900001111222233");
        let mut approved = 0i64;
        let mut flagged = 0i64;
        for _ in 0..total_ops {
            let ev: TxEvent = raw_rx.recv().unwrap();
            if ev.iban.same(&watchlist) {
                flagged += 1;
            } else {
                app_tx.send(ev).unwrap();
                approved += 1;
            }
        }
        app_tx
            .send(TxEvent {
                tx_id: 0,
                cents: 0,
                iban: ClassifiedStr(""),
            })
            .unwrap();
        (approved, flagged)
    });

    let h_settle = thread::spawn(move || {
        let mut settled = 0i64;
        let mut total_cents = 0i64;
        let mut wire_bytes = 0i64;
        loop {
            let ev = app_rx.recv().unwrap();
            if ev.tx_id == 0 {
                break;
            }
            if let Ok(raw_iban) = ev.iban.reveal(&aud_tx, 801, 1, ev.tx_id, 20) {
                wire_bytes += raw_iban.len() as i64;
                total_cents += ev.cents;
                settled += 1;
            } else {
                break;
            }
        }
        (settled, total_cents, wire_bytes)
    });

    let h_audit = thread::spawn(move || {
        let rx: Receiver<RevealEntry> = aud_rx;
        let mut checksum = 0i64;
        for _ in 0..expected_approved {
            let e = rx.recv().unwrap();
            checksum = (checksum + e.principal + e.object + e.reason) % 1_000_000_007;
        }
        (expected_approved, checksum)
    });

    h_ingest.join().unwrap();
    let (approved, flagged) = h_risk.join().unwrap();
    let (settled, total_cents, wire_bytes) = h_settle.join().unwrap();
    let (audited, audit_digest) = h_audit.join().unwrap();

    println!(
        "[RIVERFLOWS-OK] ingested={} approved={} flagged={} settled={} audited_1to1={} cents={} wire_bytes={} audit_digest={}",
        total_ops, approved, flagged, settled, audited, total_cents, wire_bytes, audit_digest
    );
}
