---
description: The two parties to a loan, and the token that makes someone the borrower or the lender.
---

# Roles

Two parties take part in a loan. The borrower publishes an offer and locks collateral. The lender funds that offer and is repaid, or claims the collateral if the deadline passes unpaid.

Holding the role token is what makes someone the borrower or the lender of a given offer. A pending offer has no lender yet, so anyone can fund it. Funding moves the lender NFT into that person's wallet, and from then on the role belongs to whoever holds the token. A position follows that token rather than a person: whoever controls the output can act in the role, and handing the output to someone else hands the role over with it.

Both tokens are issued by the transaction that [publishes the offer](../borrower/create-offer.md), one unit of each, so every offer has its own pair. Which actions each token authorizes, and the state an offer has to be in, are listed in [Actions](./actions.md).
