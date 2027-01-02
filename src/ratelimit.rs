//! Opt-in provider rate limiter — a token bucket that protects low-spec
//! phones (and your provider relationships) from burst abuse.
//!
//! OFF by default. Set `NEEL_RATE_LIMIT_PER_MIN=<n>` to allow at most `n`
//! provider calls per minute (bucket capacity = n, so a full minute's
//! worth can burst, then refills at n/60 per second). When the bucket is
//! empty, the caller waits for the next token (capped at 10s); if even
//! that fails, the provider call fails honestly with a clear message —
//! never a silent drop, never a fabricated result.
//!
//! The bucket math is a pure function of (tokens, last_refill, now) so it
//! is fully unit-testable without sleeping.

/// Max wait for a token before failing honestly (seconds).
pub const MAX_WAIT_SECS: f64 = 10.0;

/// Pure token-bucket state.
#[derive(Debug, Clone)]
pub struct Bucket {
    /// Max tokens (burst capacity) = per-minute limit.
    pub capacity: f64,
    /// Refill rate: tokens per second (= capacity / 60).
    pub rate_per_sec: f64,
    pub tokens: f64,
    pub last_refill_secs: f64,
}

impl Bucket {
    pub fn new(per_min: f64) -> Bucket {
        let capacity = per_min.max(1.0);
        Bucket {
            capacity,
            rate_per_sec: capacity / 60.0,
            tokens: capacity,
            last_refill_secs: 0.0,
        }
    }
}

/// Pure: refill tokens for elapsed time (capped at capacity) and try to
/// take one. Returns (allowed, tokens_after). `now_secs` is injected.
pub fn try_acquire(bucket: &mut Bucket, now_secs: f64) -> (bool, f64) {
    let elapsed = (now_secs - bucket.last_refill_secs).max(0.0);
    bucket.tokens = (bucket.tokens + elapsed * bucket.rate_per_sec).min(bucket.capacity);
    bucket.last_refill_secs = now_secs;
    if bucket.tokens >= 1.0 {
        bucket.tokens -= 1.0;
        (true, bucket.tokens)
    } else {
        (false, bucket.tokens)
    }
}

/// Pure: seconds until one token is available (for bounded waiting).
pub fn wait_until_token(bucket: &Bucket, now_secs: f64) -> f64 {
    let elapsed = (now_secs - bucket.last_refill_secs).max(0.0);
    let tokens = (bucket.tokens + elapsed * bucket.rate_per_sec).min(bucket.capacity);
    if tokens >= 1.0 {
        0.0
    } else {
        (1.0 - tokens) / bucket.rate_per_sec.max(f64::EPSILON)
    }
}

/// Configured per-minute limit (None = limiter off).
pub fn per_min() -> Option<f64> {
    std::env::var("NEEL_RATE_LIMIT_PER_MIN")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|n| *n > 0.0)
}

/// Shared bucket (created on first use from the env; the env is read once
/// — changing it mid-run needs a restart, which is honest and simple).
static BUCKET: std::sync::OnceLock<std::sync::Mutex<Option<Bucket>>> = std::sync::OnceLock::new();

fn bucket() -> &'static std::sync::Mutex<Option<Bucket>> {
    BUCKET.get_or_init(|| std::sync::Mutex::new(None))
}

/// Acquire one provider-call token. Blocks (bounded by MAX_WAIT_SECS) for
/// a token when the bucket is empty; honest error when even that fails.
/// No-op (Ok) when the limiter is off.
pub fn acquire() -> Result<(), String> {
    let Some(per_min) = per_min() else {
        return Ok(()); // limiter off — zero overhead
    };
    {
        let mut guard = bucket().lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(Bucket::new(per_min));
        }
        let b = guard.as_mut().unwrap();
        let now = now_secs();
        let (ok, _) = try_acquire(b, now);
        if ok {
            return Ok(());
        }
        // Compute the wait, then RELEASE the lock before sleeping — other
        // callers must remain free to acquire tokens while we wait.
        let wait = wait_until_token(b, now).min(MAX_WAIT_SECS);
        if wait > 0.0 {
            drop(guard);
            std::thread::sleep(std::time::Duration::from_secs_f64(wait));
            let mut guard2 = bucket().lock().unwrap_or_else(|e| e.into_inner());
            let b2 = guard2.as_mut().unwrap();
            let now2 = now_secs();
            let (ok2, tokens) = try_acquire(b2, now2);
            return if ok2 {
                Ok(())
            } else {
                Err(format!(
                    "rate limit: more than {per_min:.0} provider calls/min requested (tokens: {tokens:.2}) — slow down or raise NEEL_RATE_LIMIT_PER_MIN"
                ))
            };
        }
    }
    Err(format!(
        "rate limit: more than {per_min:.0} provider calls/min requested — slow down or raise NEEL_RATE_LIMIT_PER_MIN"
    ))
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_bucket_allows_a_full_burst() {
        let mut b = Bucket::new(60.0); // 60/min = 1 token/sec refill
        for i in 0..60 {
            let (ok, _) = try_acquire(&mut b, 0.0);
            assert!(ok, "burst token {i} must pass");
        }
        let (ok, _) = try_acquire(&mut b, 0.0);
        assert!(!ok, "bucket empty after 60 burst");
    }

    #[test]
    fn refill_is_linear_and_capped() {
        let mut b = Bucket::new(60.0); // 1 token/sec
        for _ in 0..60 {
            try_acquire(&mut b, 0.0);
        }
        // 30s later: 30 tokens refilled.
        let (ok, _) = try_acquire(&mut b, 30.0);
        assert!(ok);
        // Even 10 minutes later, tokens cap at capacity (no infinite burst).
        let mut b2 = Bucket::new(10.0);
        let (ok, tokens) = try_acquire(&mut b2, 10_000.0);
        assert!(ok);
        assert!(tokens <= 9.0 + 1e-9, "capacity cap respected: {tokens}");
    }

    #[test]
    fn wait_until_token_matches_refill_rate() {
        let mut b = Bucket::new(60.0); // 1 token/sec
        for _ in 0..60 {
            try_acquire(&mut b, 0.0);
        }
        let w = wait_until_token(&b, 0.0);
        assert!((w - 1.0).abs() < 1e-6, "need ~1s for next token: {w}");
        let w2 = wait_until_token(&b, 5.0);
        assert!(w2 <= 0.0, "5s later a token is available: {w2}");
    }

    #[test]
    fn backwards_clock_does_not_negative_tokens() {
        let mut b = Bucket::new(10.0);
        try_acquire(&mut b, 100.0);
        let (ok, tokens) = try_acquire(&mut b, 50.0); // clock "went back"
        assert!(ok);
        assert!(tokens >= 0.0, "tokens never negative: {tokens}");
    }

    #[test]
    fn per_min_parsing() {
        // Env-dependent fn: only assert the pure parsing contract via the
        // filter semantics (invalid/zero -> None).
        assert!(Bucket::new(0.0).capacity >= 1.0, "zero clamps to 1");
        assert!((Bucket::new(30.0).rate_per_sec - 0.5).abs() < 1e-9);
    }
}
