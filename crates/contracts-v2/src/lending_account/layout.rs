use crate::utils::layout::positions;

// Account issuance
//
// | # | Input                             | Output          |
// |---|-----------------------------------|-----------------|
// | 0 | funding, issues the account asset | account auth    |
// | 1 |                                   | lending account |
//
// The contract does not check the issuance. The SDK adds these positions after the inputs and
// outputs the transaction already has.

positions! {
    AccountIssuanceOutput {
        AccountAuth,
        LendingAccount,
    }
}

// Offer creation
//
// | # | Input                                        | Output                    |
// |---|----------------------------------------------|---------------------------|
// | 0 | account auth, issues the creator NFT         | account auth              |
// | 1 | lending account, issues the counterparty NFT | lending account           |
// | 2 | funding, issues the offer asset              | creator NFT               |
// | 3 |                                              | counterparty NFT under SA |
// | 4 |                                              | locked asset under SA     |
// | 5 |                                              | pending offer             |
// | 6 |                                              | offer metadata            |
//
// More funding inputs and change outputs go after these.

positions! {
    OfferCreationInput {
        AccountAuth,
        LendingAccount,
        Funding,
    }
}

positions! {
    OfferCreationOutput {
        AccountAuth,
        LendingAccount,
        CreatorNft,
        CounterpartyNft,
        LockedAsset,
        Offer,
        Metadata,
    }
}
