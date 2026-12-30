# rustorm-transaction-design

- Commit stays `SELECT 1; COMMIT`: a plain COMMIT hides an aborted transaction.
- Set the in-doubt mark before awaiting the commit, not after.
- Retry only serialization failures and deadlocks, and only the whole transaction.
- Timeouts use `SET LOCAL`.
- Tests that need contention use separate connections and a barrier, not sleeps.
