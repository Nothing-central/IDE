// promise_retry.rs
use crate::retry::{build_timeouts, RetryOperation, RetryOptions};
use std::future::Future;
use tokio::time::{sleep, Duration};

pub enum Attempt<T, E> {
    Done(T),
    Retry(E),
    Fatal(E),
}

pub async fn promise_retry<F, Fut, T, E>(mut fn_: F, options: RetryOptions) -> Result<T, E>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Attempt<T, E>>,
{
    let timeouts = build_timeouts(&options).expect("invalid retry options");
    let mut op: RetryOperation<E> =
        RetryOperation::new(timeouts, options.forever, options.max_retry_time);

    loop {
        let attempt_number = op.attempts();
        match fn_(attempt_number).await {
            Attempt::Done(result) => return Ok(result),
            Attempt::Fatal(err) => return Err(err),
            Attempt::Retry(err) => {
                match op.retry(err) {
                    Ok(delay_ms) => {
                        sleep(Duration::from_millis(delay_ms)).await;
                        // NOTE: Node's unref() has no tokio equivalent — dropped deliberately
                        continue;
                    }
                    Err(last_err) => return Err(last_err),
                }
            }
        }
    }
}
