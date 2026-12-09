//! Kani proofs: every labelled enum round-trips through its label.

use crate::diagnostic::{Confidence, Lifecycle, Severity};
use crate::ir::{FlowKind, LoopBound, Origin, Sink};

macro_rules! prove {
    ($name:ident, $ty:ident) => {
        /// For every variant, `parse(as_str(x)) == Some(x)`.
        #[kani::proof]
        #[kani::unwind(20)]
        fn $name() {
            let index: usize = kani::any();
            kani::assume(index < $ty::ALL.len());
            let variant = $ty::ALL[index];
            assert_eq!($ty::parse(variant.as_str()), Some(variant));
        }
    };
}

prove!(origin_labels_round_trip, Origin);
prove!(sink_labels_round_trip, Sink);
prove!(flow_kind_labels_round_trip, FlowKind);
prove!(loop_bound_labels_round_trip, LoopBound);
prove!(severity_labels_round_trip, Severity);
prove!(confidence_labels_round_trip, Confidence);
prove!(lifecycle_labels_round_trip, Lifecycle);
