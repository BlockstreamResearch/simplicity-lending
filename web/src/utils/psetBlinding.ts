import { isExtensionWallet } from '@/constants/extension-wallets'
import type { PsetBlinding } from '@/lwk/psetBuilder'
import type { WalletSignerType } from '@/providers/wallet/types'

export function getPsetBlinding(signerType: WalletSignerType | null): PsetBlinding {
  return isExtensionWallet(signerType) ? 'wallet' : 'local'
}
