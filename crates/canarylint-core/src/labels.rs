//! The one place where the written labels of the closed enums live.

/// Generates `ALL`, `as_str` and `parse` for a fieldless enum from its
/// variant-to-label table. The labels must equal the serde names; the tests
/// in `labels::tests` enforce it for every variant.
macro_rules! labelled_enum {
    ($ty:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        impl $ty {
            /// Every variant, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The written label of the variant.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $label),+
                }
            }

            /// The variant with this exact label, if any.
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($label => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}
pub(crate) use labelled_enum;

#[cfg(test)]
mod tests {
    use crate::diagnostic::{Confidence, Lifecycle, Severity};
    use crate::ir::{FlowKind, LoopBound, Origin, Sink};

    macro_rules! check {
        ($ty:ident) => {
            assert!(!$ty::ALL.is_empty());
            for &variant in $ty::ALL {
                let label = variant.as_str();
                assert_eq!($ty::parse(label), Some(variant), "{label}");
                let json = serde_json::to_string(&variant).unwrap();
                assert_eq!(json, format!("\"{label}\""), "serde name of {label}");
            }
            assert_eq!($ty::parse("no-such-label"), None);
        };
    }

    #[test]
    fn labels_round_trip_and_agree_with_serde() {
        check!(Origin);
        check!(Sink);
        check!(FlowKind);
        check!(LoopBound);
        check!(Severity);
        check!(Confidence);
        check!(Lifecycle);
    }
}
