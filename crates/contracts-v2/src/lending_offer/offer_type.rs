/// Which party creates the offer. The other party accepts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OfferType {
    /// The borrower locks the collateral and waits for a lender.
    Borrower,
    /// The lender locks the principal and waits for a borrower.
    Lender,
}

impl OfferType {
    /// Both offer types.
    pub const ALL: [Self; 2] = [Self::Borrower, Self::Lender];

    /// The offer type the contracts keep as the `is_borrower_offer` flag.
    #[must_use]
    pub fn from_is_borrower_offer(is_borrower_offer: bool) -> Self {
        if is_borrower_offer {
            Self::Borrower
        } else {
            Self::Lender
        }
    }

    /// The `is_borrower_offer` flag the contracts keep.
    #[must_use]
    pub fn is_borrower_offer(self) -> bool {
        self == Self::Borrower
    }
}
