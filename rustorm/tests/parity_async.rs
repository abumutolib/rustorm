//! The shared scenarios on the async provider.
mod common;
use rustorm::prelude::*;

type Db = AsyncDbContext;

macro_rules! w {
    ($e:expr) => {
        $e.await
    };
}
macro_rules! scenario {
    ($name:ident, |$test:ident, $db:ident| $body:block) => {
        // Multi-threaded: the test helpers block, and a dropped transaction rolls back in the background.
        #[tokio::test(flavor = "multi_thread")]
        #[ignore = "needs RUSTORM_TEST_SERVER"]
        async fn $name() {
            let $test = common::TestDb::new();
            #[allow(unused_mut)]
            let mut $db = Db::connect_with(&$test.config).await.unwrap();
            $body
        }
    };
}
include!("scenarios/mod.rs");
