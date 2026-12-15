//! Against the real omp, read-only: `cargo test -p omp-rpc -- --ignored`.
//! Needs `omp` on PATH (or `OMP` naming it). It lists providers, accounts
//! and models; it never signs in or out.

use futures_executor::block_on;
use omp_rpc::{Client, Launcher, Options};

#[test]
#[ignore = "needs omp installed"]
fn live_omp_lists_without_changing_anything() {
    let omp = std::env::var("OMP").unwrap_or_else(|_| "omp".to_owned());
    let client = block_on(Client::connect(&Launcher::rpc(omp), Options::default())).unwrap();
    assert_eq!(client.ready().protocol_version, 1);
    let providers = block_on(client.login_providers()).unwrap();
    assert!(providers.iter().any(|p| p.id == "anthropic"));
    for provider in providers.iter().filter(|p| p.authenticated) {
        block_on(client.accounts(&provider.id)).unwrap();
    }
    block_on(client.available_models()).unwrap();
    client.close();
}
