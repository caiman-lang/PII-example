# Caiman Language Glossary & Concepts Guide

Because Caiman introduces first-class primitives for **data compliance**, **least-privilege capabilities**, **GC-free deterministic concurrency**, and **compiler-enforced architecture**, several terms in `.cm` source files are new to developers coming from Rust, Go, C, Java, or TypeScript.

This guide explains what each primitive is, how it compiles, and what problem it solves.

---

## 1. Concurrency: What Is a `Riverflow` and How Does It Work?

### `Riverflow` (`spawn`)
A **riverflow** is Caiman's lightweight unit of concurrent execution (the name follows the *Caiman* theme; Caiman retires overloaded words like *"thread"*, *"fiber"*, and *"task"*).

You start a riverflow with `spawn`:

```rust
spawn risk_filter_riverflow(raw_ch, approved_ch, stats_ch, 100000);
```

#### How a Riverflow works under the hood
1. **Direct-style code (no `async` / `.await` syntax coloring):** You write normal sequential code (`let ev = recv(in_ch);`) and declare `with Suspend` on the function signature. There are no `Future` return wrappers, `Pin<Box<...>>` types, or `.await` keywords on every line.
2. **Compiled to flat C state machines (`_new` / `_step` / `_drop`):** At compile time, Caiman transforms each suspending function into an explicit C struct holding only the locals live across suspension points, plus a `switch`-based `_step` function and a deterministic `_drop` destructor. Unlike stackful green threads (such as Go goroutines, which allocate growable multi-KB stacks and require a tracing GC to scan them), a paused riverflow occupies only the exact bytes of its live state.
3. **Shard-per-core user-space scheduling (~13 ns switch):** Riverflows run cooperatively on a single OS-thread shard by default:
   - Sending and receiving across an in-memory `Channel` happens purely in user space in L1 cache, with **zero kernel `futex` / `pthread_mutex` syscalls** and **zero cross-core cache-line bouncing**.
   - When a riverflow performs non-blocking socket or timer waits, the runtime parks *only* that riverflow in the OS event reactor (`kqueue` on macOS, `epoll` / `io_uring` on Linux) and immediately steps the next ready riverflow.
4. **Deterministic seeded simulation (`caiman --seed N`):** Because suspension points and I/O capabilities are explicit to the compiler, the exact same concurrent code can run under Caiman's deterministic simulator (`caiman --seed 42`, optionally injecting packet loss, delays, or torn writes) and emit a reproducible `trace-hash`. Race conditions and audit-queue edge cases become deterministic unit tests.

```mermaid
flowchart LR
    Src["Direct-style .cm fn<br/>`fn worker(...) with Suspend`"] --> Lower["Compiler State-Machine Lowering<br/>`_new` · `_step` · `_drop` (no GC)"]
    Lower --> Sched["User-Space Shard Scheduler<br/>~13 ns channel handoff in L1 cache"]
    Lower --> Sim["Deterministic Simulator (`--seed N`)<br/>Reproducible `trace-hash`"]
    Sched --> Reactor["OS Non-Blocking Reactor<br/>`kqueue` (macOS) · `epoll` / `io_uring` (Linux)"]
```

---

### `Channel[T]` and Backpressure Policies (`Block`, `Fail`, `DropOldest`, `DropNewest`)
Riverflows share no mutable globals; they communicate by passing `Send`-safe values over **bounded typed channels**:

```rust
let audit_ch = channel(64, Block);
```

Unbounded queues do not exist in Caiman (an unbounded queue is a hidden out-of-memory crash waiting for a traffic spike). Every channel **must** specify a fixed capacity and one of four overflow policies when full:

| Policy | Behavior when the channel buffer is full | Typical use case |
| :--- | :--- | :--- |
| **`Block`** | Cooperatively suspends (`with Suspend`) the sender riverflow until a consumer frees a slot. Zero data loss. | Pipelines, compliance audit streams, financial settlement |
| **`Fail`** | Returns `Err(Full)` immediately without suspending or dropping existing items. | Admission control, fail-fast circuit breaking |
| **`DropOldest`** | Evicts the oldest unread item to make room for the newest one. *(Refused by `cls_reveal_*` audit sends so audit evidence can never be dropped!)* | Live telemetry / latest-state tickers |
| **`DropNewest`** | Discards the incoming item and keeps existing queued items. *(Also refused by `cls_reveal_*` audit sends!)* | Best-effort non-critical sampling |

---

## 2. Capability Effects (`with ...`) — Least Privilege in the Type System

In C, Go, Rust, Python, or Node.js, **every function has ambient OS authority**: a helper library named `format_iban()` or `score_risk()` can silently open an outbound HTTPS connection, read `~/.ssh`, or read environment secrets, and the compiler will not complain.

In Caiman, side effects are **compile-time capabilities** declared after `with` on public function signatures:

```rust
// Pure / capability-free: CANNOT touch network, disk, clock, randomness, FFI, channels, or spawn.
pub fn verify_consent(s: borrow SubjectRecord, scope: ConsentScope): Result[GdprError, ConsentProof]

// Can pause on channels, but guaranteed ZERO Net, ZERO Disk, ZERO Clock, ZERO Foreign C calls:
pub fn risk_filter_riverflow(in_ch: Channel[TxEvent], ...) with Suspend

// Entrypoint explicitly granted permission to spawn riverflows and suspend:
pub fn main() with Spawn, Suspend
```

### All Built-In Capability Effects

| Effect | What authority it grants | Representative operations | Error if undeclared |
| :--- | :--- | :--- | :---: |
| *(none written)* | **Pure computation only.** Cannot perform I/O, read clocks/RNG, call C FFI, spawn riverflows, or wait on channels. | Arithmetic, pattern matching, `Classified` masking, in-memory data transforms | `E0301` |
| **`Suspend`** | Cooperative suspension: waiting on a `Block` channel (`send` / `recv`), `yield()`, timers, or non-blocking I/O readiness. Grants **zero** external I/O by itself. | `recv(ch)`, `send(ch, v)`, `cls_reveal_str(...)`, `yield()` | `E0301` |
| **`Spawn`** | Starting new concurrent riverflows (`spawn f(...)`) or `race(...)`. | `spawn worker(ch)` | `E0301` |
| **`Net`** | Opening, accepting, reading, or writing network sockets. | `tcp_listen`, `tcp_connect`, `tcp_read`, `tcp_write` | `E0301` |
| **`Disk`** | Reading, creating, appending, renaming, locking, or deleting filesystem paths. | `file_open_read`, `file_create`, `file_replace`, `dir_create` | `E0301` |
| **`Clock`** | Reading wall-clock or monotonic system time (kept explicit so pure domain logic stays deterministic under replay). | `now()`, `monotonic_ms()` | `E0301` |
| **`Rand`** | Reading non-deterministic host entropy. | OS random seed builtins | `E0301` |
| **`Foreign[Lib]`** | Calling `@foreign(lib: Lib)` C ABI functions declared under `[foreign.Lib]` in `caiman.toml`. | Audited C / SIMD / TLS / SQLite / ONNX bindings | `E0301` / `E1502` |

> **No capability laundering via `spawn`:** If function `f` uses `Net` or `Disk`, writing `spawn f()` inside `g` requires `g` to **also** declare `with Spawn, Net, Disk` (`E0301`). A function can never hide network or disk access by spawning a background riverflow.

---

## 3. Data Security, PII & GDPR Primitives

| Primitive | What it is and how it works |
| :--- | :--- |
| **`Classified[T]` & `classify(x)`** | Zero-cost compile-time wrapper around `Str` or `Int`. At runtime in MIR and C, the wrapper is **completely erased** (`0` extra bytes, `0` pointer indirection, identical representation to `Str` or `Int`). At compile time, the checker blocks every route to sinks (`print`, `log` → `E0406`; `disk_write` → `E1002`) and implicit operators (`==`, `!=`, `<`, `+` → `E1401`), even when nested inside structs, enums, `Option`, `Result`, or `dyn Trait`. |
| **`classified_fields = [...]`** | Key in `caiman.toml` (e.g. `classified_fields = ["email", "iban", "national_id"]`). Every struct in that package with a matching field name **must** wrap it in `Classified[...]` or compilation fails (`E1401`). Misspelled/unused names in the list also fail (`E1506`) so typos never fail open. |
| **`cls_mask_full(c)` / `cls_mask_last(c, k)`** | Explicit redaction helpers in `std.classified`. `cls_mask_full` always returns `"****"` (hiding even length); `cls_mask_last(c, 4)` returns `"****3000"` (clamped to at most 4 trailing bytes, or `"****"` if shorter than 8 bytes). |
| **`cls_same_str(a, b)` / `cls_same_int(a, b)`** | Explicit boolean equality check between two `Classified` values without revealing plaintext. Direct `==` is a compile error (`E1401`) so every equality oracle is explicit and listed by `caiman --audit`. |
| **`cls_reveal_str(...)` & `RevealEntry`** | **Fail-closed audited unwrap.** Raw `__cls_unwrap` is locked by the compiler exclusively to the toolchain's `std/classified.cm` (`E1501` anywhere else; spoofing `package = "std"` is also `E1501`). Application code can only unwrap PII via `cls_reveal_str(val, audit_ch, principal, kind, object, reason)`, which enqueues a PII-free `RevealEntry` onto `audit_ch` via `__cls_audit_send` **before** releasing the string. If `audit_ch` is full (`Fail`, `DropOldest`, `DropNewest`) or closed, the reveal returns `Err(AuditFail::Refused)` and **releases `0` bytes**. |
| **`std.acl` (`Role`, `Permission`, `Principal`, `Granted`)** | Built-in role-based access control and separation-of-duties (`SameDuty`) matrix where `Principal` and `Granted` are `opaque` types managed by `std`. |
| **`std.audit` (`CAIMAUD1`)** | Binary hash-chained tamper-evident audit log codec and offline verifier (`AuAction::Intent`, `AuAction::Outcome`, `AuAction::Write`, `au_verify_image`). Stores actor IDs, object IDs, reason codes, and chained hashes — **never personal text** — so GDPR Art. 17 erasure never conflicts with immutable audit logs. |
| **`caiman --audit <entry.cm>`** | Static compliance analyzer built into the compiler. Outputs a machine-readable inventory of every `classified_fields` policy, every `cls_reveal_*` call site, every `cls_same_*` oracle, every C FFI call, and every function's declared/inferred capability effects. |

---

## 4. Memory & Ownership Without a Garbage Collector

Caiman achieves deterministic latency and tiny RSS (~2 MB) **without a tracing Garbage Collector** using clear parameter modes:

| Syntax | Meaning |
| :--- | :--- |
| **`x: T` (value / default)** | Passed as an owned/counted value; cleaned up deterministically when its scope ends. |
| **`x: borrow T`** | Read-only lent reference (`0` copies, `0` refcount atomic traffic). Cannot be stored beyond the call or mutated. |
| **`x: var Bytes`** | Exclusive in-place mutable reference to a buffer owned by a caller's `var` binding. Alias-free at compile time (`E0113`). |
| **`unique type Name { ... }`** | Single-owner linear/move-only record (cannot be implicitly aliased or copied; freed deterministically on scope exit). |
| **`resource type Name closes Err { ... on_unwind(self) ... }`** | Linear handle (sockets, files, TLS sessions) that **must** be closed or cleaned up via `on_unwind` (`E0107` if forgotten). |
| **`arena a budget 4096 { ... }`** | Region-based bump allocator with a hard byte ceiling (`budget`). All allocations inside the block free in `O(1)` when the block exits; exceeding the budget fails predictably rather than exhausting host RAM. |
| **`discard expr;`** | Explicit statement required when intentionally ignoring a non-unit return value (prevents silently ignored errors; recorded by `caiman --audit`). |
| **`expr?` & `try { ... }`** | **Zero-cost monadic `Result[E, T]` composition** (Caiman's equivalent of Scala's `for { x <- expr } yield ...` over `Either`, without heap `flatMap` closures or boxed `Right` allocations). Unwraps `Ok(v)` or short-circuits immediately on `Err(e)`, compiling down to stack values and a direct C conditional branch. |

---

## 5. Bounded-Context & Hexagonal Manifest Keys (`caiman.toml`)

Every directory with a `caiman.toml` is a **closed-world bounded context** verified at compile time:

| Manifest Key | Purpose | Violation Code |
| :--- | :--- | :---: |
| **`package = "domain"`** | Names the bounded context (`"std"` is reserved exclusively for the toolchain's standard library). | `E1501` / `E1502` |
| **`layer = 2`** | Numeric architectural layer. A package may only depend on packages at a **strictly lower** layer (`std = 1` < `domain = 2` < `ports = 3` < `application = 4` < `adapters = 5` < `app = 6`). Cycles are impossible. | `E1504` / `E1503` |
| **`depends = ["std", "domain"]`** | Explicit allowlist of packages this context may import. Using anything undeclared fails the build. | `E1502` / `E1507` |
| **`exposes = [...]`** | Exact list of types, traits, and functions visible outside the package. Everything omitted is package-private, enabling whole-package dead-code elimination and devirtualization. | `E1501` / `E1506` |
| **`shared = ["std", "domain"]`** | Packages whose types are allowed to appear in this package's public `exposes` signatures (prevents accidental leakage of internal adapter types across boundaries). | `E1505` |
| **`opaque = ["ConsentProof"]`** | Exposes the type *name* so external layers can pass and hold it, while forbidding struct literals, pattern matching, or field reads/writes outside the defining package. Makes domain proof tokens unforgeable. | `E0706` |
| **`aggregates = ["SubjectRecord"]`** | Makes the DDD Aggregate Root `opaque` outside its package **and** forbids embedding one aggregate inside another aggregate by value. | `E0706` |

---

## 6. Compiler Error Codes Reference (Seen in This Repository)

| Code | Meaning |
| :---: | :--- |
| **`E0301`** | **Least-Privilege Capability Violation:** Function performs or spawns an effect (`Net`, `Disk`, `Clock`, `Rand`, `Suspend`, `Spawn`, `Foreign`) not declared in its `with ...` clause. |
| **`E0406`** | **PII Sink Violation:** A `Classified[T]` value (or a struct/enum/`Option`/`Result`/`dyn Trait` holding one) reached `print`, `log`, or test output sinks without redaction (`cls_mask_*`). |
| **`E0706`** | **Opaque / Aggregate Boundary Violation:** Code outside the defining package tried to forge a struct literal, destructure, or read/write fields of an `opaque` or `aggregates` type (such as `ConsentProof` or `SubjectRecord`). |
| **`E1002`** | **Raw Disk Sink Violation:** Attempted `disk_write` of a type holding a `Classified[T]` wrapper. |
| **`E1401`** | **Type / Policy Violation:** Unwrapped field listed in `classified_fields` (`iban: Str` instead of `Classified[Str]`), direct `==` comparison on `Classified[T]`, or string concatenation `+` on `Classified[T]`. |
| **`E1501`** | **Encapsulation / Toolchain Intrinsics Violation:** Calling an unexposed package item, calling restricted `__cls_unwrap` outside `std/classified.cm`, or spoofing `package = "std"`. |
| **`E1504`** | **Hexagonal Layer Violation:** A package at `layer = N` attempted to depend on a package at `layer >= N` (e.g. `domain` importing `adapters`). |
| **`E1506`** | **Manifest Drift / Typo Violation:** `exposes`, `opaque`, `aggregates`, or `classified_fields` names an item or field that does not exist in the package (fails closed on typos). |
