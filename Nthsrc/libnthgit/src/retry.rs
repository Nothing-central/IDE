// retry.rs
use std::time::Instant;

pub struct RetryOptions {
    pub retries: Option<u32>,
    pub factor: f64,
    pub min_timeout: u64,
    pub max_timeout: u64,
    pub randomize: bool,
    pub forever: bool,
    pub max_retry_time: Option<u64>,
    pub unref: bool,
}

impl Default for RetryOptions {
    fn default() -> Self {
        Self {
            retries: Some(10),
            factor: 2.0,
            min_timeout: 1_000,
            max_timeout: u64::MAX,
            randomize: false,
            forever: false,
            max_retry_time: None,
            unref: false,
        }
    }
}

fn create_timeout(attempt: u32, opts: &RetryOptions) -> u64 {
    let rand_factor = if opts.randomize {
        rand::random::<f64>()
    } else {
        0.0
    };
    let base =
        (1.0 + rand_factor) * (opts.min_timeout.max(1) as f64) * opts.factor.powi(attempt as i32);
    (base.round() as u64).min(opts.max_timeout)
}

pub fn build_timeouts(opts: &RetryOptions) -> Result<Vec<u64>, String> {
    if opts.min_timeout > opts.max_timeout {
        return Err("minTimeout is greater than maxTimeout".to_string());
    }
    let mut timeouts = Vec::new();
    if let Some(retries) = opts.retries {
        for i in 0..retries {
            timeouts.push(create_timeout(i, opts));
        }
        timeouts.sort_unstable();
    } else if opts.forever {
        timeouts.push(create_timeout(0, opts));
    }
    Ok(timeouts)
}

pub struct RetryOperation<E> {
    attempts: u32,
    errors: Vec<E>,
    timeouts: Vec<u64>,
    cached_timeouts: Option<Vec<u64>>,
    max_retry_time: u64,
    operation_start: Instant,
}

impl<E> RetryOperation<E> {
    pub fn new(timeouts: Vec<u64>, forever: bool, max_retry_time: Option<u64>) -> Self {
        let cached_timeouts = if forever {
            Some(timeouts.clone())
        } else {
            None
        };
        Self {
            attempts: 1,
            errors: Vec::new(),
            timeouts,
            cached_timeouts,
            max_retry_time: max_retry_time.unwrap_or(u64::MAX),
            operation_start: Instant::now(),
        }
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    // CHANGED: Option<u64> -> Result<u64, E>
    // Ok(delay_ms) = retry, Err(last_err) = exhausted
    pub fn retry(&mut self, err: E) -> Result<u64, E> {
        self.errors.push(err);

        if self.operation_start.elapsed().as_millis() as u64 >= self.max_retry_time {
            return Err(self.errors.pop().unwrap());
        }

        let timeout = if !self.timeouts.is_empty() {
            Some(self.timeouts.remove(0))
        } else if let Some(cached) = &self.cached_timeouts {
            self.errors.pop();
            cached.last().copied()
        } else {
            None
        };

        match timeout {
            Some(t) => {
                self.attempts += 1;
                Ok(t)
            }
            None => Err(self.errors.pop().unwrap()),
        }
    }
}
