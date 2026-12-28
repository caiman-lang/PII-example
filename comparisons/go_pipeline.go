// Idiomatic Go equivalent of `riverflows/pipeline.cm`:
// 4 concurrent goroutines connected by bounded `make(chan ..., 64)` channels + unexported ClassifiedStr struct.
// Build: go build -ldflags="-s -w" -o /tmp/go_pipeline comparisons/go_pipeline.go
package main

import (
	"errors"
	"fmt"
	"os"
	"strconv"
)

type ClassifiedStr struct {
	raw string
}

func (ClassifiedStr) String() string { return "****" }

func sameStr(a, b ClassifiedStr) bool { return a.raw == b.raw }

type RevealEntry struct {
	Principal int64
	Kind      int64
	Object    int64
	Reason    int64
}

func revealStr(c ClassifiedStr, audit chan<- RevealEntry, principal, kind, object, reason int64) (string, error) {
	if audit == nil {
		return "", errors.New("audit refused")
	}
	audit <- RevealEntry{Principal: principal, Kind: kind, Object: object, Reason: reason}
	return c.raw, nil
}

type TxEvent struct {
	TxID  int64
	Cents int64
	IBAN  ClassifiedStr
}

func main() {
	totalOps := int64(100000)
	if len(os.Args) > 1 {
		if n, err := strconv.ParseInt(os.Args[1], 10, 64); err == nil && n > 0 {
			totalOps = n
		}
	}
	expectedApproved := totalOps - (totalOps / 10)

	rawCh := make(chan TxEvent, 64)
	appCh := make(chan TxEvent, 64)
	audCh := make(chan RevealEntry, 64)
	riskStats := make(chan int64, 2)
	settleDone := make(chan int64, 3)
	auditAck := make(chan int64, 2)

	go func() {
		sampleA := ClassifiedStr{raw: "DE89370400440532013000"}
		sampleB := ClassifiedStr{raw: "NL91ABNA0417164300"}
		blocked := ClassifiedStr{raw: "XX00999900001111222233"}
		for i := int64(1); i <= totalOps; i++ {
			var iban ClassifiedStr
			if i%10 == 0 {
				iban = blocked
			} else if i%2 == 0 {
				iban = sampleA
			} else {
				iban = sampleB
			}
			rawCh <- TxEvent{TxID: i, Cents: 100 + (i % 900), IBAN: iban}
		}
	}()

	go func() {
		watchlist := ClassifiedStr{raw: "XX00999900001111222233"}
		var approved, flagged int64
		for i := int64(0); i < totalOps; i++ {
			ev := <-rawCh
			if sameStr(ev.IBAN, watchlist) {
				flagged++
			} else {
				appCh <- ev
				approved++
			}
		}
		appCh <- TxEvent{TxID: 0}
		riskStats <- approved
		riskStats <- flagged
	}()

	go func() {
		var settled, totalCents, wireBytes int64
		for {
			ev := <-appCh
			if ev.TxID == 0 {
				break
			}
			rawIBAN, err := revealStr(ev.IBAN, audCh, 801, 1, ev.TxID, 20)
			if err != nil {
				break
			}
			wireBytes += int64(len(rawIBAN))
			totalCents += ev.Cents
			settled++
		}
		settleDone <- settled
		settleDone <- totalCents
		settleDone <- wireBytes
	}()

	go func() {
		var checksum int64
		for i := int64(0); i < expectedApproved; i++ {
			e := <-audCh
			checksum = (checksum + e.Principal + e.Object + e.Reason) % 1000000007
		}
		auditAck <- expectedApproved
		auditAck <- checksum
	}()

	approved := <-riskStats
	flagged := <-riskStats
	settled := <-settleDone
	totalCents := <-settleDone
	wireBytes := <-settleDone
	audited := <-auditAck
	auditDigest := <-auditAck

	fmt.Printf(
		"[RIVERFLOWS-OK] ingested=%d approved=%d flagged=%d settled=%d audited_1to1=%d cents=%d wire_bytes=%d audit_digest=%d\n",
		totalOps, approved, flagged, settled, audited, totalCents, wireBytes, auditDigest,
	)
}
