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

// Accept
//
// | # | Input                     | Output, borrower offer             | Output, lender offer |
// |---|---------------------------|------------------------------------|----------------------|
// | 0 | offer                     | counterparty NFT                   | counterparty NFT     |
// | 1 | counterparty NFT under SA | active offer                       | active offer         |
// | 2 | locked asset under SA     | collateral under SA                | collateral under SA  |
// | 3 | Tick                      | principal under borrower AssetAuth | Tick burned          |
// | 4 | Verifier                  | Tick burned                        | Verifier burned      |
// | 5 |                           | Verifier burned                    |                      |

positions! {
    AcceptInput {
        Offer,
        /// Under the ScriptAuth of the offer.
        CounterpartyNft,
        /// The collateral of a borrower offer or the principal of a lender offer, under the
        /// ScriptAuth of the offer.
        LockedAsset,
        Tick,
        Verifier,
    }
}

positions! {
    BorrowerOfferAcceptOutput {
        CounterpartyNft,
        Offer,
        /// Under the ScriptAuth of the active offer.
        Collateral,
        /// Under the AssetAuth of the borrower.
        BorrowerPrincipal,
        /// Burned.
        Tick,
        /// Burned.
        Verifier,
    }
}

positions! {
    LenderOfferAcceptOutput {
        CounterpartyNft,
        Offer,
        /// Under the ScriptAuth of the active offer.
        Collateral,
        /// Burned.
        Tick,
        /// Burned.
        Verifier,
    }
}

// Cancel
//
// | # | Input                     | Output                  |
// |---|---------------------------|-------------------------|
// | 0 | creator NFT               | offer burned            |
// | 1 | offer                     | creator NFT burned      |
// | 2 | counterparty NFT under SA | counterparty NFT burned |
// | 3 | locked asset under SA     |                         |

positions! {
    CancelInput {
        CreatorNft,
        Offer,
        /// Under the ScriptAuth of the offer.
        CounterpartyNft,
        /// Under the ScriptAuth of the offer.
        LockedAsset,
    }
}

positions! {
    /// All burned.
    CancelOutput {
        Offer,
        CreatorNft,
        CounterpartyNft,
    }
}

// Lender liquidation
//
// | # | Input                 | Output             |
// |---|-----------------------|--------------------|
// | 0 | lender NFT            | lender NFT burned  |
// | 1 | offer                 | offer burned       |
// | 2 | collateral under SA   | Tick burned        |
// | 3 | Tick                  |                    |
// | 4 | vault, if has_vault   |                    |
//
// The vault places its own output.

positions! {
    LenderLiquidationInput {
        LenderNft,
        Offer,
        /// Under the ScriptAuth of the offer.
        Collateral,
        Tick,
        /// Only when the offer has a vault.
        Vault,
    }
}

positions! {
    /// All burned.
    LenderLiquidationOutput {
        LenderNft,
        Offer,
        Tick,
    }
}

// Third-party liquidation
//
// | # | Input                 | Output                                          |
// |---|-----------------------|-------------------------------------------------|
// | 0 | offer                 | offer burned                                    |
// | 1 | collateral under SA   | Tick burned                                     |
// | 2 | Tick                  | Verifier burned                                 |
// | 3 | Verifier              | finalized vault                                 |
// | 4 | vault, if has_vault   | protocol collateral under harvester AssetAuth,  |
// |   |                       | if the liquidation fee is not zero              |

positions! {
    ThirdPartyLiquidationInput {
        Offer,
        /// Under the ScriptAuth of the offer.
        Collateral,
        Tick,
        Verifier,
        /// Only when the offer has a vault.
        Vault,
    }
}

positions! {
    ThirdPartyLiquidationOutput {
        /// Burned.
        Offer,
        /// Burned.
        Tick,
        /// Burned.
        Verifier,
        /// Finalized.
        Vault,
        /// Under the AssetAuth of the protocol harvester, only when the liquidation fee is not
        /// zero.
        ProtocolCollateral,
    }
}

// Partial repayment
//
// | # | Input                 | Output              |
// |---|-----------------------|---------------------|
// | 0 | borrower NFT          | borrower NFT        |
// | 1 | offer                 | active offer        |
// | 2 | collateral under SA   | collateral under SA |
// | 3 | Tick                  | Tick burned         |
// | 4 | Verifier              | Verifier burned     |
// | 5 | vault, if has_vault   | vault               |

positions! {
    PartialRepaymentInput {
        BorrowerNft,
        Offer,
        /// Under the ScriptAuth of the offer.
        Collateral,
        Tick,
        Verifier,
        /// Only when the offer has a vault.
        Vault,
    }
}

positions! {
    PartialRepaymentOutput {
        BorrowerNft,
        Offer,
        /// Under the ScriptAuth of the new offer.
        Collateral,
        /// Burned.
        Tick,
        /// Burned.
        Verifier,
        Vault,
    }
}

// Final repayment
//
// | # | Input                 | Output              |
// |---|-----------------------|---------------------|
// | 0 | borrower NFT          | borrower NFT burned |
// | 1 | offer                 | offer burned        |
// | 2 | collateral under SA   | Tick burned         |
// | 3 | Tick                  | finalized vault     |
// | 4 | vault, if has_vault   |                     |

positions! {
    FinalRepaymentInput {
        BorrowerNft,
        Offer,
        /// Under the ScriptAuth of the offer.
        Collateral,
        Tick,
        /// Only when the offer has a vault.
        Vault,
    }
}

positions! {
    FinalRepaymentOutput {
        /// Burned.
        BorrowerNft,
        /// Burned.
        Offer,
        /// Burned.
        Tick,
        /// Finalized.
        Vault,
    }
}

// The `attach_*` methods of the offer add the inputs under its ScriptAuth right after the offer
// input, and `attach_creation` adds the collateral output right after the offer output. The build
// fails when a layout breaks that.
const _: () = {
    assert!(is_right_after(
        AcceptInput::Offer.index(),
        AcceptInput::CounterpartyNft.index()
    ));
    assert!(is_right_after(
        AcceptInput::CounterpartyNft.index(),
        AcceptInput::LockedAsset.index()
    ));
    assert!(is_right_after(
        CancelInput::Offer.index(),
        CancelInput::CounterpartyNft.index()
    ));
    assert!(is_right_after(
        CancelInput::CounterpartyNft.index(),
        CancelInput::LockedAsset.index()
    ));

    assert!(is_right_after(
        LenderLiquidationInput::Offer.index(),
        LenderLiquidationInput::Collateral.index()
    ));
    assert!(is_right_after(
        ThirdPartyLiquidationInput::Offer.index(),
        ThirdPartyLiquidationInput::Collateral.index()
    ));
    assert!(is_right_after(
        PartialRepaymentInput::Offer.index(),
        PartialRepaymentInput::Collateral.index()
    ));
    assert!(is_right_after(
        FinalRepaymentInput::Offer.index(),
        FinalRepaymentInput::Collateral.index()
    ));

    assert!(is_right_after(
        BorrowerOfferAcceptOutput::Offer.index(),
        BorrowerOfferAcceptOutput::Collateral.index()
    ));
    assert!(is_right_after(
        LenderOfferAcceptOutput::Offer.index(),
        LenderOfferAcceptOutput::Collateral.index()
    ));
    assert!(is_right_after(
        PartialRepaymentOutput::Offer.index(),
        PartialRepaymentOutput::Collateral.index()
    ));
};

const fn is_right_after(position: u32, next: u32) -> bool {
    next == position + 1
}
