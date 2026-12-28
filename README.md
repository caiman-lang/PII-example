# Caiman `PII-example` — Hexagonal Architecture GDPR & PII Compliance

Pure **Caiman (`.cm`)** repository (no compiler or runtime sources included) comparing **two identical Hexagonal Architecture services side by side**:

1. **`compliant/` — Compiles & Runs (`exit 0`)**: PII (`email`, `iban`, `national_id`) is protected by zero-cost `Classified[Str]` wrappers, unforgeable `opaque` GDPR consent & RBAC tokens, masked operational projections, fail-closed audited reveal (`cls_reveal_str`), and a PII-free hash-chained audit ledger (`std.audit`).
2. **`violation/` — Rejected by the Compiler (`exit 1`)**: The exact same 5-layer Hexagonal service where a developer introduces the classic production PII mistakes (logging an email to `log(...)`, printing an IBAN during SEPA adapter debugging, concatenating `Classified[Str]` into a raw wire string without an audited reveal, or comparing PII with `==`), plus companion checks in `violation_other_checks/` for unwrapped DTO fields (`classified_fields`) and forged GDPR consent tokens (`opaque`).

---

## Architecture (Both Examples)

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

```text
PII-example/
├── caiman-lint.toml
├── compliant/                                      # Example 1: COMPILES & RUNS
│   ├── domain/       (caiman.toml, subject.cm)     # Layer 2
│   ├── ports/        (caiman.toml, outbound.cm)    # Layer 3
│   ├── application/  (caiman.toml, gdpr_service.cm)# Layer 4
│   ├── adapters/     (caiman.toml, infra.cm)       # Layer 5
│   └── app/          (caiman.toml, main.cm)        # Layer 6 + sanitized test suite
├── violation/                                      # Example 2: REJECTED AT COMPILE TIME
│   ├── domain/       (caiman.toml, subject.cm)     # Layer 2
│   ├── ports/        (caiman.toml, outbound.cm)    # Layer 3
│   ├── application/  (caiman.toml, gdpr_service.cm)# Layer 4 (E0406 log leak + E1401 `==`)
│   ├── adapters/     (caiman.toml, infra.cm)       # Layer 5 (E0406 print leak + E1401 raw `+`)
│   └── app/          (caiman.toml, main.cm)        # Layer 6
└── violation_other_checks/
    ├── unwrapped_pii_dto/       (E1401 missing Classified[Str] on `iban: Str`)
    └── forged_consent_adapter/  (E0706 adapter forging opaque `ConsentProof`)
```

---

## Side-by-Side Comparison

### Example 1 — `compliant/` (Compiles & Runs on Interpreter and Native C)

In `compliant/adapters/infra.cm`, the SEPA clearing adapter verifies GDPR Art. 6 `ConsentProof` and RBAC `RoleClearance`, and unwraps the IBAN **exclusively** through fail-closed `cls_reveal_str` onto an audit channel:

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

#### Command & Output (`caiman compliant/app/main.cm` and `caiman --run-c compliant/app/main.cm`)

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

#### Dual-Engine Test & Memory Footprint (`caiman test --wide --perf compliant/app/main.cm`)

```text
      unit                             wall  allocs   frees   live  peak_live     zeroed      rss  name
PASS  compliant/app/main.cm:164       4.0ms      17      17      0       4146       4296    2064K  RBAC and separation of duties block unauthorized roles
PASS  compliant/app/main.cm:172       4.4ms      37      37      0      42805      39067    2240K  fail-closed audit channel refuses IBAN reveal and records failed outcome
PASS  compliant/app/main.cm:195       4.2ms      36      36      0      43881      39659    2224K  Art. 17 erasure shreds PII, blocks future processing, and keeps audit chain valid
PASS  compliant/app/main.cm:226       4.2ms      20      20      0      37325      66330    2208K  bit-flip tampering inside audit ledger is detected immediately
test result: ok. 4 passed; 0 failed; 0 todo; 0 errors; 0 engine diffs; 4 units, engines interp+c (cc -O0), 0.50s, 110 allocs (C)
```

- **Caiman heap (`peak_live`)**: `4.1 KB` – `43.9 KB` (`live = 0` bytes retained at exit; `allocs == frees`).
- **Process RSS (`aarch64-macos`, 16 KB pages + `dyld`/`libSystem`)**: `2.06 MB` – `2.24 MB` (`1.47 MiB` peak dirty memory footprint; `207 KB` standalone `cc -O2` Mach-O binary).
- **Sanitizer verification (`--sanitize`, `ASan + UBSan + LSan`)**: Also passes `4/4` with `0` leaks and `0` engine diffs (Clang's AddressSanitizer runtime adds ~27 MB of shadow-memory/quarantine tables when `--sanitize` is enabled).

---

### Example 2 — `violation/` (Does NOT Compile — Exact Compiler Rejection)

In `violation/application/gdpr_service.cm` and `violation/adapters/infra.cm`, a developer commits four common PII violations:

```rust
// violation/application/gdpr_service.cm
log(email_cls);                    // line 26: accidental PII trace leak
if email_cls == email_cls { ... }  // line 29: implicit `==` equality oracle on PII

// violation/adapters/infra.cm
print("[SEPA-DEBUG] transmitting cents=", req.cents, "to IBAN=", iban_cls); // line 39: stdout leak
let raw_payload = "SEPA_DEST:" + iban_cls;                                  // line 42: unaudited unwrap
```

#### Command & Exact Compiler Output (`caiman violation/app/main.cm` → `exit 1`)

```text
error[E0406]: `Classified[String]` is not Loggable, so it cannot reach a log sink: a Classified wrapper at line 26 of violation/application/gdpr_service.cm
error[E1401]: `Classified[String]` holds a Classified wrapper, which cannot be compared with `==`, `!=` or an ordering at line 29 of violation/application/gdpr_service.cm
help: compare with `cls_same_str` or `cls_same_int` from std/classified.cm, which return only a Bool
error[E0406]: `Classified[String]` holds a Classified wrapper, so it cannot reach `print` at line 39 of violation/adapters/infra.cm
help: show it masked with `cls_mask_full` or `cls_mask_last` from std/classified.cm
error[E1401]: type mismatch: expected String, found Classified[String] at line 42 of violation/adapters/infra.cm
help: give a value of type String here, or change what it is used for
```

---

### Companion Schema & Boundary Rejections (`violation_other_checks/`)

1. **Forgetting `Classified[Str]` on a struct field named in `classified_fields = ["email", "iban"]`** (`caiman violation_other_checks/unwrapped_pii_dto/main.cm` → `exit 1`):
   ```text
   error[E1401]: field `iban` of `InboundWebhookDto` is listed in `classified_fields` of the manifest caiman.toml of package `unwrapped_dto`, so its type must be `Classified[Int]` or `Classified[Str]`, found `Str` at line 3 of violation_other_checks/unwrapped_pii_dto/main.cm
   ```
2. **Adapter attempting to forge an `opaque` GDPR `ConsentProof` outside `domain`** (`caiman violation_other_checks/forged_consent_adapter/main.cm` → `exit 1`):
   ```text
   error[E0706]: `ConsentProof` is opaque outside package `domain`: a literal in package `forged_consent_adapter`; only a function that `domain` exposes may build or open it at line 6 of violation_other_checks/forged_consent_adapter/main.cm
   ```

---

## License

Apache-2.0. See [LICENSE](LICENSE).
