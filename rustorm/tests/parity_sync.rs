//! The shared scenarios on the blocking provider.
#[allow(unused_imports)]
mod common;
use rustorm::prelude::*;

type Db = DbContext;

macro_rules! w {
    ($e:expr) => {
        $e
    };
}
macro_rules! scenario {
    ($name:ident, |$test:ident, $db:ident| $body:block) => {
        #[test]
        #[ignore = "needs RUSTORM_TEST_SERVER"]
        fn $name() {
            let $test = common::TestDb::new();
            #[allow(unused_mut)]
            let mut $db = Db::connect_with(&$test.config).unwrap();
            $body
        }
    };
}
include!("scenarios/mod.rs");
