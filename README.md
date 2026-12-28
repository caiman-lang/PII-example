# Caiman Sneak Preview — Compile-Time PII/GDPR, Least Privilege & Riverflows

> **Status & Scope (Technical Sneak Preview):** This repository publishes real **Caiman (`.cm`)** application source code, compiler diagnostics, and measured outputs ahead of the open-source toolchain cut (`caiman-lang/caiman`). No compiler or runtime binaries are shipped here yet. Caiman targets **headless backend, financial/enterprise business logic, distributed services, and data/ML pipelines** (UI/DOM is an explicit non-goal).

Most languages treat **PII redaction**, **least-privilege I/O**, and **Hexagonal Architecture** as team conventions enforced by code review, linters, or runtime reflection. **Caiman** is **deterministic by default and explicit by contract**:

- **No tracing Garbage Collector, no hidden exceptions, and no ambient OS authority.**
- Every source of I/O or external non-determinism (`Net`, `Disk`, `Clock`, `Rand`, `Foreign`), every failure (`Result`, exhaustive `match`), every queue bound & overflow policy (`Block` / `Fail` / `Drop*`), every architectural layer (`layer`, `opaque`), and every sensitive field (`Classified[T]`, `0`-byte runtime wrapper cost) **must be typed and declared in code — otherwise it does not compile**.
- Functions without `Clock`, `Rand`, `Net`, or `Disk` are **mathematically deterministic bit-for-bit** (including IEEE-754 `Float` via `-ffp-contract=off`), and concurrent **`Riverflows`** replay deterministically step-for-step from a seed (`caiman --seed N`).

This repository contains three runnable examples plus equivalent **Rust, Go, and C11** reference implementations:

1. [`compliant/`](compliant/) — **Hexagonal Architecture GDPR/PII service that compiles & runs (`exit 0`)** on both Caiman's interpreter and native C backend (`2.0–2.2 MB` RSS, `4.1–43.9 KB` live heap, `0` leaks).
2. [`violation/`](violation/) & [`violation_other_checks/`](violation_other_checks/) — **The same Hexagonal service with common production security mistakes, rejected at compile time (`exit 1`)**, with verbatim compiler errors (`E0406`, `E1401`, `E0706`, `E0301`).
3. [`riverflows/`](riverflows/) & [`comparisons/`](comparisons/) — **4-stage concurrent `Riverflows` pipeline** (`100,000` events / `280,000` bounded-channel hops + `90,000` fail-closed audited PII reveals + deterministic `--seed 42` trace), compared directly against **Rust**, **Go**, and **C11**.

> **New to Caiman?** Read the quick glossary right below, or see **[`GLOSSARY.md`](GLOSSARY.md)** for a full deep dive into how `Riverflows`, capability effects (`Net`, `Disk`, `Suspend`), `Classified[T]`, GC-free ownership, and `caiman.toml` bounded contexts work.

---

## 0. Quick Glossary of Caiman Concepts (Full Details in [`GLOSSARY.md`](GLOSSARY.md))

### Concurrency: What Is a `Riverflow`?
- **`Riverflow` (`spawn`)**: Caiman's lightweight concurrent execution unit (named after the *Caiman* theme; Caiman retires overloaded terms like *"thread"*, *"fiber"*, and *"task"*). You write normal sequential code (`let ev = recv(ch);`) without `async`/`.await` syntax coloring, and the compiler lowers each riverflow into a compact **C state machine** (`_new` / `_step` / `_drop`) with **no tracing Garbage Collector**. Riverflows multiplex cooperatively per CPU shard in user space (~`13 ns` channel handoff in L1 cache, zero kernel `futex`/mutex calls on fast paths), park on OS `kqueue`/`epoll` only for real I/O, and can be replayed deterministically from a seed (`caiman --seed 42`) producing a verifiable `trace-hash`.
- **`Channel[T]` (`channel(cap, policy)`)**: Bounded typed queue between riverflows. Unbounded queues do not exist; every channel declares its capacity and overflow policy (`Block` suspends the sender; `Fail` returns `Err(Full)`; `DropOldest` / `DropNewest` shed load explicitly — and audit reveals refuse `Drop*` channels so evidence is never lost).

### Least-Privilege Capability Effects (`with ...`)
In Caiman, functions do **not** have ambient OS authority. A public function can only perform side effects declared in its `with` clause (and `spawn` propagates `Net`/`Disk`/`Clock` to the caller, so background tasks cannot launder capabilities; violations fail with **`E0301`**):

| Capability | What it allows | If omitted from `pub fn` |
| :--- | :--- | :--- |
| *(no `with` clause)* | Pure computation only | Statically guaranteed **zero** I/O, clock, RNG, FFI, channels, or spawning |
| **`Suspend`** | Cooperatively pausing on `Channel` `send`/`recv`, `yield()`, or timers | Cannot block/yield; `with Suspend` alone still guarantees **zero `Net` and zero `Disk`** |
| **`Spawn`** | Launching concurrent riverflows (`spawn f(...)`) | Cannot start background tasks |
| **`Net`** | Network sockets (`tcp_listen`, `tcp_connect`, `tcp_read`, `tcp_write`) | **Compile error `E0301`** on any network access |
| **`Disk`** | Filesystem access (`file_open_read`, `file_create`, `dir_create`, `disk_write`) | **Compile error `E0301`** on any file/directory access |
| **`Clock` / `Rand` / `Foreign[Lib]`** | System clocks, host entropy, or audited `[foreign.Lib]` C ABI calls | **Compile error `E0301` / `E1502`** |

### PII, Ownership & Hexagonal Manifest Primitives
- **`Classified[T]` & `classify(x)`**: Compile-time PII wrapper around `Str` or `Int` **erased at runtime (`0` extra bytes)**. Blocked from `print`/`log` (`E0406`), `disk_write` (`E1002`), and `==`/`+` (`E1401`). Shown masked via `cls_mask_full` (`"****"`) or `cls_mask_last(c, 4)` (`"****3000"`).
- **`cls_reveal_str(...)`**: **Fail-closed audited unwrap.** Raw unwrap is compiler-locked to `std/classified.cm` (`E1501`). `cls_reveal_str` enqueues a PII-free `RevealEntry` on an audit `Channel` **before** returning plaintext; if the audit channel is full or closed, `0` bytes are released.
- **`classified_fields` / `opaque` / `aggregates` / `layer` (`caiman.toml`)**: Package-level compiler rules enforcing `Classified[...]` on named DTO fields (`E1401`), unforgeable domain tokens like `ConsentProof` (`E0706`), and strict Hexagonal layer ordering (`E1504`).
- **`borrow` / `var` / `discard`**: GC-free ownership modes (`borrow T` = read-only lent reference; `var Bytes` = alias-free mutable buffer borrow; `discard expr;` = explicit acknowledgment of an unused return value, tracked by `caiman --audit`).

---

## 1. Security, Compliance & Least-Privilege Comparison (`Caiman` vs `Rust` vs `Go` vs `C11`)

| Guarantee / Property | C11 | Go (`1.27`) | Rust (`1.95`) | Caiman |
| :--- | :--- | :--- | :--- | :--- |
| **Accidental PII log/stdout leak** (`print` / `log` / `disk_write`) | Compiles (`char*` prints anywhere) | Compiles (`fmt.Printf("%+v", s)` or `reflect` reads struct fields unless custom formatters cover every wrapper) | Preventable via custom newtype omitting `Display`/`Debug` | **Compile error `E0406` / `E1002`** (`Classified[T]` erased at run time: `0` bytes overhead, transitive across structs, enums, `Option`, `Result`, `dyn Trait`) |
| **Forgotten PII wrapper on a new DTO field** (`iban: Str`) | Compiles | Compiles | Compiles (must remember wrapper manually on every struct) | **Compile error `E1401`** (`classified_fields = ["email", "iban"]` in `caiman.toml`; typos in manifest are `E1506`) |
| **Fail-closed audited PII reveal** (no unwrap without audit record) | Manual | Manual | Any module/crate with `.expose_secret()` can unwrap without an audit sink | **Compiler + Runtime fail-closed**: raw `__cls_unwrap` is restricted to toolchain `std/classified.cm` (`E1501` elsewhere); `cls_reveal_str` enqueues `RevealEntry` **before** releasing data (`0` bytes released if audit channel is full) |
| **Least-Privilege capability effects** (block covert `Net` / `Disk` in pure or scoring code) | Ambient OS authority | Ambient OS authority (`net.Dial` / `os.Open` allowed anywhere) | Ambient OS authority (`TcpStream` / `File` allowed in any safe fn) | **Compile error `E0301`**: functions without `with Net` or `with Disk` cannot touch sockets or files; `caiman --audit` inventories every effect & reveal site |
| **Hexagonal layers & unforgeable domain proofs** (`ConsentProof`) | Headers only | Package `internal/`, no numeric layer enforcement | Module/crate `pub`, no built-in layer enforcement | **Compile error `E1504` (layer violation) & `E0706` (`opaque` / `aggregates`)** directly in `caiman.toml` |
| **Memory & Concurrency model** | Manual `malloc`/`free` + `pthreads` | Tracing GC + M:N goroutines | Ownership/borrowing (no GC) + `std::thread` or external `async` runtime | Ownership/borrowing + budgeted `arena` (**no tracing GC**) + built-in **Riverflows** (`spawn`, `Channel`) + deterministic **`--seed` fault simulator** |

---

## 2. Side-by-Side PII & GDPR Example (`compliant/` vs `violation/`)

Both [`compliant/`](compliant/) and [`violation/`](violation/) share the same 5-layer Hexagonal Architecture:

```mermaid
flowchart TD
    App["Layer 6: app (Composition Root)<br/>app/main.cm"]
    Adapters["Layer 5: adapters (Driven Infrastructure)<br/>InMemorySubjectVault · SepaWireAdapter · HashChainedAuditLedger"]
    Application["Layer 4: application (GDPR Use Cases)<br/>onboard_subject · lookup_masked_profile · execute_sepa_payout · export_dsar_art15 · forget_subject_art17"]
    Ports["Layer 3: ports (Outbound Trait Contracts)<br/>SubjectVaultPort · SepaClearingPort · AuditLedgerPort"]
    Domain["Layer 2: domain (Aggregate, RBAC & Opaque Proofs)<br/>SubjectRecord · ConsentProof · RoleClearance · ErasureReceipt"]
    Std["Layer 1: std (Toolchain Standard Library)<br/>std.classified · std.acl · std.audit"]

    App --> Application
    App --> Adapters
    App --> Domain
    App --> Ports
    Adapters --> Ports
    Adapters --> Domain
    Application --> Ports
    Application --> Domain
    Ports --> Domain
    Domain --> Std
```

### A. `compliant/` — Compiles & Runs (`exit 0`)

In [`compliant/adapters/infra.cm`](compliant/adapters/infra.cm), the SEPA wire adapter requires an unforgeable `ConsentProof` (GDPR Art. 6) and `RoleClearance` (`std.acl` RBAC), and unwraps the IBAN **only** via fail-closed `cls_reveal_str`:

```rust
let iban_cls = subject_iban_classified(rec);
let actor = clearance_actor(clearance);
match cls_reveal_str(iban_cls, audit_ch, actor, 1, sid, 20) {
    Ok(raw_iban) => {
        let wire_len = len(raw_iban);
        let masked = project_masked_view(rec);
        Ok(PayoutSettlement {
            subject_id: sid,
            cents: req.cents,
            iban_masked: masked.iban_masked,
            iban_wire_len: wire_len,
            audit_intent_seq: self.clearing_node,
        })
    },
    Err(_) => Err(GdprError::AuditRefused),
}
```

**Execution output (`caiman compliant/app/main.cm` and `caiman --run-c compliant/app/main.cm` — identical on both engines):**

```text
[1-ONBOARD] subject=1001 email=**** iban=****3000 nid=****
[2-SUPPORT-VIEW] subject=1001 iban=****3000 email=****
[2-RBAC-BLOCKED] support agent actor=701 denied ExecuteSepaPayout
[3-SEPA-PAYOUT] subject=1001 cents=245000 iban=****3000 wire_len=22 intent_seq=2
[4-FAIL-CLOSED] audit channel full -> reveal REFUSED, 0 PII bytes released
[5-DSAR-ART15] subject=1001 email_len=28 iban=****3000 verified_audit_entries=7
[6-ERASURE-ART17] erased_subject=1001
[7-POST-ERASURE] payout after Art. 17 erasure -> BLOCKED (SubjectErased)
[REVEAL-AUDIT] principal=801 kind=1 subject=1001 reason=20
[REVEAL-AUDIT] principal=901 kind=2 subject=1001 reason=30
[8-AUDIT-VERIFIED] hash_chain=OK entries=8 bytes=789 reveals_audited=2
```

**Dual-engine test & memory footprint (`caiman test --wide --perf compliant/app/main.cm`):**

```text
      unit                             wall  allocs   frees   live  peak_live     zeroed      rss  name
PASS  compliant/app/main.cm:164       4.0ms      17      17      0       4146       4296    2064K  RBAC and separation of duties block unauthorized roles
PASS  compliant/app/main.cm:172       4.4ms      37      37      0      42805      39067    2240K  fail-closed audit channel refuses IBAN reveal and records failed outcome
PASS  compliant/app/main.cm:195       4.2ms      36      36      0      43881      39659    2224K  Art. 17 erasure shreds PII, blocks future processing, and keeps audit chain valid
PASS  compliant/app/main.cm:226       4.2ms      20      20      0      37325      66330    2208K  bit-flip tampering inside audit ledger is detected immediately
test result: ok. 4 passed; 0 failed; 0 todo; 0 errors; 0 engine diffs; 4 units, engines interp+c (cc -O0), 0.50s, 110 allocs (C)
```

### B. `violation/` — Rejected at Compile Time (`exit 1`)

In [`violation/application/gdpr_service.cm`](violation/application/gdpr_service.cm) and [`violation/adapters/infra.cm`](violation/adapters/infra.cm), a developer writes four typical production bugs:

```rust
// violation/application/gdpr_service.cm
log(email_cls);                    // line 26: accidental PII trace leak
if email_cls == email_cls { ... }  // line 29: implicit `==` equality oracle on PII

// violation/adapters/infra.cm
print("[SEPA-DEBUG] transmitting cents=", req.cents, "to IBAN=", iban_cls); // line 39: stdout leak
let raw_payload = "SEPA_DEST:" + iban_cls;                                  // line 42: unaudited unwrap
```

**Exact compiler output (`caiman violation/app/main.cm` → `exit 1`):**

```text
error[E0406]: `Classified[String]` is not Loggable, so it cannot reach a log sink: a Classified wrapper at line 26 of violation/application/gdpr_service.cm
error[E1401]: `Classified[String]` holds a Classified wrapper, which cannot be compared with `==`, `!=` or an ordering at line 29 of violation/application/gdpr_service.cm
help: compare with `cls_same_str` or `cls_same_int` from std/classified.cm, which return only a Bool
error[E0406]: `Classified[String]` holds a Classified wrapper, so it cannot reach `print` at line 39 of violation/adapters/infra.cm
help: show it masked with `cls_mask_full` or `cls_mask_last` from std/classified.cm
error[E1401]: type mismatch: expected String, found Classified[String] at line 42 of violation/adapters/infra.cm
help: give a value of type String here, or change what it is used for
```

### C. Schema, Consent & Least-Privilege Compile-Time Rejections ([`violation_other_checks/`](violation_other_checks/))

1. **Unwrapped PII field in a webhook DTO (`classified_fields = ["email", "iban"]`)** — [`unwrapped_pii_dto/main.cm`](violation_other_checks/unwrapped_pii_dto/main.cm):
   ```text
   error[E1401]: field `iban` of `InboundWebhookDto` is listed in `classified_fields` of the manifest caiman.toml of package `unwrapped_dto`, so its type must be `Classified[Int]` or `Classified[Str]`, found `Str` at line 3 of violation_other_checks/unwrapped_pii_dto/main.cm
   ```
2. **Adapter forging an `opaque` GDPR `ConsentProof` outside `domain`** — [`forged_consent_adapter/main.cm`](violation_other_checks/forged_consent_adapter/main.cm):
   ```text
   error[E0706]: `ConsentProof` is opaque outside package `domain`: a literal in package `forged_consent_adapter`; only a function that `domain` exposes may build or open it at line 6 of violation_other_checks/forged_consent_adapter/main.cm
   ```
3. **Least-Privilege Violation — pure scoring function attempting covert socket & file I/O** — [`exfiltration_least_privilege_E0301/main.cm`](violation_other_checks/exfiltration_least_privilege_E0301/main.cm):
   ```text
   error[E0301]: function `score_transaction_pure` uses effect `Net` it did not declare (via `tcp_connect`) at line 12
   help: add `with Net` to `score_transaction_pure` or move the call out of it
   error[E0301]: function `score_transaction_pure` uses effect `Suspend` it did not declare (via `tcp_connect`) at line 12
   help: add `with Suspend` to `score_transaction_pure` or move the call out of it
   error[E0301]: function `score_transaction_pure` uses effect `Disk` it did not declare (via `file_create`) at line 13
   help: add `with Disk` to `score_transaction_pure` or move the call out of it
   ```

---

## 3. Concurrent `Riverflows` Pipeline & Ops Comparison (`riverflows/` vs `comparisons/`)

[`riverflows/pipeline.cm`](riverflows/pipeline.cm) runs **4 concurrent riverflows** over bounded `64`-slot `Block` channels (`O(1)` queue memory, no tracing GC):

1. `ingest_riverflow` (`with Suspend`): streams `100,000` `TxEvent` messages carrying `Classified[Str]` IBANs.
2. `risk_filter_riverflow` (`with Suspend` **only** — compiler-enforced **0 `Net` and 0 `Disk` privileges**): filters `10,000` watchlist events via `cls_same_str` without unwrapping PII and forwards `90,000` approved events.
3. `settlement_riverflow` (`with Suspend`): performs `90,000` fail-closed `cls_reveal_str` calls onto a bounded `Channel[RevealEntry]`.
4. `audit_sink_riverflow` (`with Suspend`): drains all `90,000` `RevealEntry` audit records in 1:1 lockstep.

### Deterministic Seeded Simulation (`caiman --seed 42 riverflows/pipeline.cm 20`)

Every concurrent schedule in Caiman can be replayed deterministically from a seed with a cryptographic/structural trace hash:

```text
step 78: riverflow 0 runs
step 79: riverflow 0 prints: [RIVERFLOWS-OK] ingested=20 approved=18 flagged=2 settled=18 audited_1to1=18 cents=1980 wire_bytes=356 audit_digest=14958
step 80: riverflow 0 finishes
trace-hash: cb8f47bb07ee2a53
```

### Measured 100,000-Event Pipeline (`280,000` Channel Hops + `90,000` Audited Reveals)

All implementations in [`riverflows/pipeline.cm`](riverflows/pipeline.cm) and [`comparisons/`](comparisons/) produce the exact same verified output:

```text
[RIVERFLOWS-OK] ingested=100000 approved=90000 flagged=10000 settled=90000 audited_1to1=90000 cents=49464000 wire_bytes=1780000 audit_digest=573889972
```

| Implementation | Scheduling Model | Median Wall (IQR, `N=9`) | Channel Msg Hops/s | Peak RSS | Stripped Binary | Compile-Time PII + Least-Privilege Checks |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| [`rust_coop_pipeline.rs`](comparisons/rust_coop_pipeline.rs) (`rustc 1.95 -O`) | Hand-rolled 1-thread `VecDeque` state loop | `4.30 ms` (`0.22 ms`) | `65.1M / s` | `2,048 KB` | `351 KB` | `1 / 6` (custom newtype only) |
| **[`riverflows/pipeline.cm`](riverflows/pipeline.cm) (Caiman → C via `clang -O2`)** | **4 `spawn` Riverflows (`Channel(64, Block)` on 1 shard)** | **`7.98 ms` (`1.25 ms`)** | **`35.1M / s`** | **`2,048 KB`** | **`99 KB`** | **`6 / 6` (`E0406`, `E1401`, `E1501`, `E0706`, `E0301`, `E1504`)** |
| [`go_pipeline.go`](comparisons/go_pipeline.go) (`go 1.27.5`, `GOMAXPROCS=1`) | 4 goroutines (`chan` cap 64, 1 P, tracing GC) | `9.65 ms` (`0.44 ms`) | `29.0M / s` | `4,208 KB` | `1,567 KB` | `0 / 6` |
| [`go_pipeline.go`](comparisons/go_pipeline.go) (`go 1.27.5`, default M:N) | 4 goroutines (`chan` cap 64, multi-P, tracing GC) | `17.01 ms` (`1.39 ms`) | `16.5M / s` | `4,752 KB` | `1,567 KB` | `0 / 6` |
| [`rust_pipeline.rs`](comparisons/rust_pipeline.rs) (`rustc 1.95 -O`) | 4 OS threads (`mpsc::sync_channel(64)`) | `27.27 ms` (`2.25 ms`) | `10.3M / s` | `2,272 KB` | `435 KB` | `1 / 6` (custom newtype only) |
| [`c11_pipeline.c`](comparisons/c11_pipeline.c) (`clang -O2`, `pthread`) | 4 OS threads (mutex/condvar 64-slot ring) | `34.17 ms` (`7.37 ms`) | `8.2M / s` | `1,920 KB` | `33 KB` | `0 / 6` |

**Methodology & Provenance:**
- **Date & Host:** `2026-12-28`, `aarch64-macos` (Apple Silicon Mac, shared development host — treat wall-time intervals on a shared host as directional; a dedicated native `x86_64-linux-gnu` runner comparison will accompany the `v0.1.0` benchmark kit).
- **Toolchain & Flags:** Caiman compiler commit `047fcdbde` emitting C compiled via `Apple clang 21.0.0 -O2 -fvisibility=hidden` + `strip`; `rustc 1.95.0 -C opt-level=2 -C strip=symbols`; `go1.27.5 darwin/arm64 -ldflags="-s -w"`; `pipeline.cm` SHA-256 `9a765d750044afff810cdb78d44998d2b0858ac7dfcbb5a12602333013ebc1c3`.
- **Why two Rust rows are shown:** Caiman compiles high-level `spawn` riverflows into cooperative single-shard C state machines (`_new` / `_step` / `_drop`), avoiding kernel futex wakeups across 64-slot channels. Comparing only against OS-thread `std::sync::mpsc::sync_channel` (`27.27 ms`) would conflate language cost with kernel thread wakeups, so [`rust_coop_pipeline.rs`](comparisons/rust_coop_pipeline.rs) (`4.30 ms`) is included as the hand-rolled single-thread ceiling. Caiman stays competitive with Go and hand-written Rust while keeping Go-like `spawn`/`Channel` ergonomics, `99 KB` binaries, `2.0 MB` RSS without a tracing GC, and static compliance guarantees.

---

## License

Apache-2.0. See [LICENSE](LICENSE).
