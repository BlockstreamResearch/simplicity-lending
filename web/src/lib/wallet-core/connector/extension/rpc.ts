import type { NetworkName } from '@/constants/env'
import { EXTENSION_WALLET_CONFIG, type ExtensionWallet } from '@/constants/extension-wallets'

// Each extension injects the same CAIP-25/CAIP-27 provider under its EXTENSION_WALLET_CONFIG key:
// a dapp opens a session with wallet_createSession, then calls every wallet method through
// wallet_invokeMethod.
// Method shapes follow the Liquid Wallet RPC profile (ELIP-207).
export interface ExtensionProvider {
  request<T>(args: { method: string; params?: unknown }): Promise<T>
  on(args: { event: string; listener: (event: { data: { chainId?: string } }) => void }): () => void
}

declare global {
  interface Window extends Partial<Record<ExtensionWallet, ExtensionProvider>> {}
}

type Caip25Scopes = Record<
  string,
  { accounts?: string[]; methods: string[]; notifications: string[] }
>

export interface ExtensionSession {
  scopedProperties?: Record<string, Record<string, unknown>>
  sessionScopes: Caip25Scopes
}

export interface ExtensionWalletDescriptorResult {
  accountIdentifier: string
  descriptors: Array<{ descriptor?: string; format: string }>
}

export interface ExtensionAddressResult {
  address: string
}

export interface ExtensionUtxo {
  /** Confidential address of the coin's script, explicit coins too (except on change addresses). */
  address: string
  /** Base units, as a decimal string. */
  amount: string
  /** CAIP-19-style id: `bip122:<chain>/elip144:<asset hex>`. */
  assetId: string
  scriptPubKey: string
  /** False while unconfirmed. */
  spendable: boolean
  txid: string
  vout: number
}

export interface ExtensionGetUtxosResult {
  accountIdentifier: string
  utxos: ExtensionUtxo[]
}

export interface ExtensionSignPsetParams {
  pset: string
  signInputs: Array<{ index: number; address: string; sighashTypes?: number[] }>
  broadcast?: boolean
}

export interface ExtensionSignPsetResult {
  pset: string
}

const PROVIDER_WAIT_MS = 3_000

const CHAIN_IDS: Partial<Record<NetworkName, string>> = {
  liquid: 'bip122:1466275836220db2944ca059a3a10ef6',
  liquidtestnet: 'bip122:a771da8e52ee6ad581ed1e9a99825e5b',
}

const EXTENSION_METHODS = ['getWalletDescriptor', 'getAddress', 'getUTXOs', 'signPset']

export function extensionChainId(wallet: ExtensionWallet, network: NetworkName): string {
  const chainId = CHAIN_IDS[network]
  if (!chainId) {
    throw new Error(
      `${EXTENSION_WALLET_CONFIG[wallet].name} does not support the ${network} network`,
    )
  }
  return chainId
}

/** The extension injects its provider at document_start, but a fresh tab can still race it. */
export async function waitForExtension(wallet: ExtensionWallet): Promise<ExtensionProvider> {
  const deadline = Date.now() + PROVIDER_WAIT_MS
  let provider = window[wallet]
  while (!provider) {
    if (Date.now() >= deadline) {
      throw new Error(
        `${EXTENSION_WALLET_CONFIG[wallet].name} extension not found. Install it and reload the page`,
      )
    }
    await new Promise(resolve => setTimeout(resolve, 50))
    provider = window[wallet]
  }
  return provider
}

export function getSession(provider: ExtensionProvider): Promise<ExtensionSession> {
  return provider.request<ExtensionSession>({ method: 'wallet_getSession' })
}

export async function hasLiveSession(
  provider: ExtensionProvider,
  chainId: string,
): Promise<boolean> {
  const { sessionScopes } = await getSession(provider)
  const grantedMethods = sessionScopes[chainId]?.methods ?? []
  return EXTENSION_METHODS.every(method => grantedMethods.includes(method))
}

export function createSession(
  provider: ExtensionProvider,
  chainId: string,
): Promise<ExtensionSession> {
  return provider.request<ExtensionSession>({
    method: 'wallet_createSession',
    params: { optionalScopes: { [chainId]: { methods: EXTENSION_METHODS, notifications: [] } } },
  })
}

export function switchChain(provider: ExtensionProvider, chainId: string): Promise<unknown> {
  return provider.request({ method: 'wallet_switchChain', params: { chainId } })
}

export function revokeSession(provider: ExtensionProvider): Promise<unknown> {
  return provider.request({ method: 'wallet_revokeSession' })
}

export function invokeMethod<T>(
  provider: ExtensionProvider,
  chainId: string,
  method: string,
  params?: unknown,
): Promise<T> {
  return provider.request<T>({
    method: 'wallet_invokeMethod',
    params: { scope: chainId, request: { method, params } },
  })
}
