import type { Pset, Wollet, WolletDescriptor } from 'lwk_wasm'

import type { ConnectionStatus, WalletCoin, WalletType } from '../types'

// id/appLink/cancel are null/undefined for connectors that resolve immediately (Jade, seed).
export interface WalletRequest<T> {
  readonly id: string | null
  readonly appLink?: string | null
  readonly result: Promise<T>
  cancel?(): Promise<void>
}

export type SelectedAccount = 'current' | 'other-connected' | 'not-connected' | 'unknown'

export interface WalletConnector {
  readonly id: string | null
  connect(): Promise<void>
  disconnect(options?: { revoke?: boolean }): Promise<void>
  getDescriptor(variant: WalletType): Promise<WalletRequest<WolletDescriptor>>
  signPset(pset: Pset): Promise<WalletRequest<Pset>>
  isConnected: boolean
  getConnectionStatus(): Promise<ConnectionStatus>
  getVerifiedReceiveAddress?(variant: WalletType, wollet: Wollet): Promise<string>

  getCoins?(assetIds: string[]): Promise<WalletCoin[]>
  receiveAddress?(): string | null
  onAccountSelect?(listener: () => void): () => void
  getSelectedAccount?(): Promise<SelectedAccount>
}
