---
description: The four terms a borrower sets when creating an offer — collateral, principal, fee, and term — and the loan-to-value check the app applies on top.
---

# Offer parameters

A borrower sets four things when creating an offer: how much collateral is locked, how much principal they want, the fee on top of that principal, and how long the loan lasts. All four become parameters of the contract, so publishing an offer with different values means publishing a different contract. Nothing here can be edited afterwards.

On Liquid testnet the collateral asset is [tL-BTC](https://blockstream.info/liquidtestnet/asset/144c654344aa716d6f3abcc1ca90e5641e4e2a7f633bc09fe3baf64585819a49) and the principal asset is [TEST](https://blockstream.info/liquidtestnet/asset/38fca2d939696061a8f76d4e6b5eecd54e3b4221c846f24a6b279e79952850a5). The amounts below are in those assets.

## Collateral

The collateral is the amount of tL-BTC the borrower locks in the contract. Each repayment releases a share of it, and the rest stays there until the offer is cancelled, repaid in full, or liquidated. The lender is paid from it only in that last case.

## Principal

The principal is the amount of TEST the borrower wants to receive. The app requires at least 0.1 TEST. The lender provides it when funding the offer, and it sits in an output the borrower then [claims](../borrower/claim-principal.md). Until that claim, the app offers no repayment action.

## Fee

The fee is an interest rate in basis points, fixed for the whole term. A basis point is a hundredth of a percent, and 10000 of them make 100%, so the amount owed on top of the principal is `principal × rate ÷ 10000`. A rate of 500 is 5%: 1000 TEST borrowed costs 50 TEST, and the borrower repays 1050 TEST. The rate does not accrue. Repaying on the first day costs the same as repaying on the last, and [repaying in parts](../borrower/repay.md#repay-a-part) costs the same as repaying at once.

The app lets the borrower type the fee as an amount. It divides that amount by the principal, keeps the whole number of basis points, and stores the rate. Both that division and the contract's own multiplication round down, so the fee the contract actually collects can come out slightly below the amount that was typed. The smallest fee the app accepts is 0.1 TEST.

The rate is stored in two places, at two widths. Publishing an offer writes it into the `OP_RETURN` metadata as a `u16`, and the app enforces the same bound, so a published offer stops at 65535 basis points, or 655.35%. The lending program then takes that value as `PRINCIPAL_INTEREST_RATE`, a `u64`, and places no such ceiling of its own.

The offer also fixes the protocol fee rate: the share of the fee paid to the protocol, in basis points from 0 to 10000. It is written into the same `OP_RETURN` metadata as a `u16` and taken by the lending program as `PROTOCOL_FEE_RATE`. A rate of 0 leaves the whole fee to the lender. The app creates offers with a rate of 1000, or 10%. The indexer lists only offers whose rate is in its configuration, and by default that is the same 1000.

The app also shows an APR. That figure annualizes the fee against the principal and the term so offers of different lengths can be compared. It is not a rate the contract charges. APR is computed from the whole fee, which is what the borrower owes. APR After Fees leaves out the protocol's share, so it is what the lender earns.

## Term

The term is stored as a block height: the latest block when the app builds the offer, plus a number of blocks chosen up front. The app offers 7, 14, 30, and 90 days and converts them at roughly one Liquid block per minute, so 7 days is 10080 blocks. Blocks are not exactly one minute apart, so the deadline in clock time is an estimate.

Which actions this height blocks is covered in [Actions](./actions.md).

## Loan-to-value

Loan-to-value is not one of the four terms, and the contract does not store it. The app compares the principal, counting 1 TEST as 1 USD, with the current value of the collateral and refuses to publish an offer above 55%. That check happens once, at creation, and it is not repeated afterwards. Without a price for the collateral, the app skips it. On the offer page, a lender sees the current loan-to-value, which compares the debt still owed with the collateral still locked. A fall in the collateral's price during the term does not liquidate the loan. Only the deadline does.

How these values are entered is covered in [Create an offer](../borrower/create-offer.md). What a lender sees before funding is covered in [Review an offer](../lender/review-offer.md).
