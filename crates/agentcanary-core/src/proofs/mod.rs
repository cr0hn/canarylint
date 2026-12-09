//! Mathematical verification: Kani proofs (bounded, `cargo kani`) and proptest
//! property tests at larger sizes. See `docs/development/verification.md`.

#[cfg(kani)]
mod graph;
#[cfg(kani)]
mod ir;
#[cfg(kani)]
mod labels;
#[cfg(kani)]
mod spec;

#[cfg(test)]
mod props;
