// C11 + pthread bounded ring-buffer equivalent of `riverflows/pipeline.cm`:
// 4 threads communicating over 64-slot mutex/condvar bounded channels (zero compile-time PII or effect guarantees).
// Build: cc -O2 -fvisibility=hidden comparisons/c11_pipeline.c -lpthread -o /tmp/c11_pipeline && strip /tmp/c11_pipeline
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    int64_t tx_id;
    int64_t cents;
    const char *iban;
    size_t iban_len;
} TxEvent;

typedef struct {
    int64_t principal;
    int64_t kind;
    int64_t object;
    int64_t reason;
} RevealEntry;

#define CAP 64

typedef struct {
    TxEvent buf[CAP];
    size_t head, tail, count;
    pthread_mutex_t mu;
    pthread_cond_t not_empty, not_full;
} TxChan;

typedef struct {
    RevealEntry buf[CAP];
    size_t head, tail, count;
    pthread_mutex_t mu;
    pthread_cond_t not_empty, not_full;
} AudChan;

static void tx_chan_init(TxChan *c) {
    memset(c, 0, sizeof(*c));
    pthread_mutex_init(&c->mu, NULL);
    pthread_cond_init(&c->not_empty, NULL);
    pthread_cond_init(&c->not_full, NULL);
}

static void tx_send(TxChan *c, TxEvent ev) {
    pthread_mutex_lock(&c->mu);
    while (c->count == CAP) pthread_cond_wait(&c->not_full, &c->mu);
    c->buf[c->tail] = ev;
    c->tail = (c->tail + 1) % CAP;
    c->count++;
    pthread_cond_signal(&c->not_empty);
    pthread_mutex_unlock(&c->mu);
}

static TxEvent tx_recv(TxChan *c) {
    pthread_mutex_lock(&c->mu);
    while (c->count == 0) pthread_cond_wait(&c->not_empty, &c->mu);
    TxEvent ev = c->buf[c->head];
    c->head = (c->head + 1) % CAP;
    c->count--;
    pthread_cond_signal(&c->not_full);
    pthread_mutex_unlock(&c->mu);
    return ev;
}

static void aud_chan_init(AudChan *c) {
    memset(c, 0, sizeof(*c));
    pthread_mutex_init(&c->mu, NULL);
    pthread_cond_init(&c->not_empty, NULL);
    pthread_cond_init(&c->not_full, NULL);
}

static void aud_send(AudChan *c, RevealEntry e) {
    pthread_mutex_lock(&c->mu);
    while (c->count == CAP) pthread_cond_wait(&c->not_full, &c->mu);
    c->buf[c->tail] = e;
    c->tail = (c->tail + 1) % CAP;
    c->count++;
    pthread_cond_signal(&c->not_empty);
    pthread_mutex_unlock(&c->mu);
}

static RevealEntry aud_recv(AudChan *c) {
    pthread_mutex_lock(&c->mu);
    while (c->count == 0) pthread_cond_wait(&c->not_empty, &c->mu);
    RevealEntry e = c->buf[c->head];
    c->head = (c->head + 1) % CAP;
    c->count--;
    pthread_cond_signal(&c->not_full);
    pthread_mutex_unlock(&c->mu);
    return e;
}

typedef struct {
    int64_t total_ops;
    int64_t expected_approved;
    TxChan raw_ch, app_ch;
    AudChan aud_ch;
    int64_t approved, flagged, settled, total_cents, wire_bytes, audited, audit_digest;
} Ctx;

static void *ingest_fn(void *arg) {
    Ctx *ctx = (Ctx *)arg;
    const char *a = "DE89370400440532013000";
    const char *b = "NL91ABNA0417164300";
    const char *x = "XX00999900001111222233";
    for (int64_t i = 1; i <= ctx->total_ops; i++) {
        const char *ib = (i % 10 == 0) ? x : ((i % 2 == 0) ? a : b);
        size_t len = (i % 10 == 0) ? 22 : ((i % 2 == 0) ? 22 : 18);
        tx_send(&ctx->raw_ch, (TxEvent){i, 100 + (i % 900), ib, len});
    }
    return NULL;
}

static void *risk_fn(void *arg) {
    Ctx *ctx = (Ctx *)arg;
    const char *watch = "XX00999900001111222233";
    int64_t app = 0, flg = 0;
    for (int64_t i = 0; i < ctx->total_ops; i++) {
        TxEvent ev = tx_recv(&ctx->raw_ch);
        if (ev.iban_len == 22 && memcmp(ev.iban, watch, 22) == 0) {
            flg++;
        } else {
            tx_send(&ctx->app_ch, ev);
            app++;
        }
    }
    tx_send(&ctx->app_ch, (TxEvent){0, 0, "", 0});
    ctx->approved = app;
    ctx->flagged = flg;
    return NULL;
}

static void *settle_fn(void *arg) {
    Ctx *ctx = (Ctx *)arg;
    int64_t set = 0, cents = 0, wb = 0;
    for (;;) {
        TxEvent ev = tx_recv(&ctx->app_ch);
        if (ev.tx_id == 0) break;
        aud_send(&ctx->aud_ch, (RevealEntry){801, 1, ev.tx_id, 20});
        wb += (int64_t)ev.iban_len;
        cents += ev.cents;
        set++;
    }
    ctx->settled = set;
    ctx->total_cents = cents;
    ctx->wire_bytes = wb;
    return NULL;
}

static void *audit_fn(void *arg) {
    Ctx *ctx = (Ctx *)arg;
    int64_t sum = 0;
    for (int64_t i = 0; i < ctx->expected_approved; i++) {
        RevealEntry e = aud_recv(&ctx->aud_ch);
        sum = (sum + e.principal + e.object + e.reason) % 1000000007LL;
    }
    ctx->audited = ctx->expected_approved;
    ctx->audit_digest = sum;
    return NULL;
}

int main(int argc, char **argv) {
    Ctx ctx;
    memset(&ctx, 0, sizeof(ctx));
    ctx.total_ops = (argc > 1 && atoll(argv[1]) > 0) ? atoll(argv[1]) : 100000;
    ctx.expected_approved = ctx.total_ops - (ctx.total_ops / 10);
    tx_chan_init(&ctx.raw_ch);
    tx_chan_init(&ctx.app_ch);
    aud_chan_init(&ctx.aud_ch);

    pthread_t t1, t2, t3, t4;
    pthread_create(&t1, NULL, ingest_fn, &ctx);
    pthread_create(&t2, NULL, risk_fn, &ctx);
    pthread_create(&t3, NULL, settle_fn, &ctx);
    pthread_create(&t4, NULL, audit_fn, &ctx);
    pthread_join(t1, NULL);
    pthread_join(t2, NULL);
    pthread_join(t3, NULL);
    pthread_join(t4, NULL);

    printf(
        "[RIVERFLOWS-OK] ingested=%lld approved=%lld flagged=%lld settled=%lld audited_1to1=%lld cents=%lld wire_bytes=%lld audit_digest=%lld\n",
        (long long)ctx.total_ops, (long long)ctx.approved, (long long)ctx.flagged,
        (long long)ctx.settled, (long long)ctx.audited, (long long)ctx.total_cents,
        (long long)ctx.wire_bytes, (long long)ctx.audit_digest
    );
    return 0;
}
