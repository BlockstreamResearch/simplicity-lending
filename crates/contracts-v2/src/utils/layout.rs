/// An enum whose variants are the fixed positions of a spending path, in order, so the position of
/// a variant is its index.
macro_rules! positions {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl $name {
            /// The position in the transaction.
            #[must_use]
            pub const fn index(self) -> u32 {
                self as u32
            }
        }
    };
}

pub(crate) use positions;
