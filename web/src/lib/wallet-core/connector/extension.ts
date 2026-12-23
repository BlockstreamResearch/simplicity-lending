import { Address, AssetId, OutPoint, Pset, WolletDescriptor } from 'lwk_wasm'

import type { NetworkName } from '@/constants/env'
import { EXTENSION_WALLET_CONFIG, type ExtensionWallet } from '@/constants/extension-wallets'
import { bytesToHex } from '@/utils/hex'

import type { ConnectionStatus, WalletCoin } from '../types'
import { ExtensionAccountChangedError } from './errors'
import {
  createSession,
  type ExtensionAddressResult,
  extensionChainId,
  type ExtensionGetUtxosResult,
  type ExtensionProvider,
  type ExtensionSignPsetParams,
  type ExtensionSignPsetResult,
  type ExtensionUtxo,
  type ExtensionWalletDescriptorResult,
  getSession,
  hasLiveSession,
  invokeMethod,
  revokeSession,
  switchChain,
  waitForExtension,
} from './extension/rpc'
import type { SelectedAccount, WalletConnector, WalletRequest } from './types'

const SIGHASH_ALL = 1
const RESPONSE_TIMEOUT_MS = 150_000

function outpointKey(txid: string, vout: number): string {
  return `${txid}:${vout}`
}

// getUTXOs doesn't report heights, only whether a coin is spendable (confirmed); the app
// reads height() solely as a confirmed/unconfirmed flag.
function toWalletCoin(utxo: ExtensionUtxo): WalletCoin {
  return {
    outpoint: () => new OutPoint(outpointKey(utxo.txid, utxo.vout)),
    height: () => (utxo.spendable ? 1 : undefined),
    unblinded: () => ({
      asset: () => AssetId.fromString(utxo.assetId.slice(utxo.assetId.lastIndexOf(':') + 1)),
      value: () => BigInt(utxo.amount),
    }),
  }
}

/**
 * Experimental connector for the browser extensions listed in EXTENSION_WALLET_CONFIG, signing
 * through their `signPset` (not the tx manifest flow).
 *
 * The extension keeps its SLIP-77 blinding key, per the Liquid Wallet RPC profile: it discloses a
 * public `elwpkh(xpub)` descriptor and reports coins through `getUTXOs` (asset and amount,
 * no blinding factors). So the app can't see the user's coins through its own Wollet:
 * - coins come from `getUTXOs` (see getCoins);
 * - the app builds an unblinded PSET with them (see lwk/psetBuilder);
 * - the extension blinds the outputs with its own secrets and signs its inputs (see signPset).
 */
export class ExtensionConnector implements WalletConnector {
  private provider: ExtensionProvider | null = null
  private firstAddress: ExtensionAddressResult | null = null
  private _id: string | null = null
  private readonly chainId: string
  /** Coins from the last getCoins call, by outpoint. */
  private coins = new Map<string, ExtensionUtxo>()
  private readonly cancellation = new AbortController()

  constructor(
    private readonly wallet: ExtensionWallet,
    network: NetworkName,
    private readonly resumeOnly: boolean,
  ) {
    this.chainId = extensionChainId(wallet, network)
  }

  get id(): string | null {
    return this._id
  }

  get isConnected(): boolean {
    return this.provider !== null
  }

  async connect(): Promise<void> {
    if (this.provider) return
    const provider = await waitForExtension(this.wallet)
    if (this.resumeOnly) {
      if (await hasLiveSession(provider, this.chainId)) this.provider = provider
      return
    }
    const session = await this.waitForResponse(createSession(provider, this.chainId))
    if (!session.sessionScopes[this.chainId]) {
      await this.waitForResponse(switchChain(provider, this.chainId))
    }
    this.provider = provider
  }

  async disconnect({ revoke = false } = {}): Promise<void> {
    this.cancellation.abort(new Error(`${this.name} request was canceled`))
    const provider = this.provider
    this.provider = null
    this._id = null
    this.coins.clear()
    this.firstAddress = null
    if (provider && revoke) await revokeSession(provider).catch(() => undefined)
  }

  async getDescriptor(): Promise<WalletRequest<WolletDescriptor>> {
    const provider = this.requireProvider()
    const [result, firstAddress] = await Promise.all([
      invokeMethod<ExtensionWalletDescriptorResult>(provider, this.chainId, 'getWalletDescriptor', {
        descriptorType: 'publicWalletDescriptor',
        descriptorFormat: [{ format: 'bip380-bip389-multipath' }],
      }),
      invokeMethod<ExtensionAddressResult>(provider, this.chainId, 'getAddress', {
        index: 0,
        confidential: true,
      }),
    ])
    const publicDescriptor = result.descriptors[0]?.descriptor
    if (!publicDescriptor) throw new Error(`${this.name} did not return a wallet descriptor`)

    this.firstAddress = firstAddress
    this._id = result.accountIdentifier
    const descriptor = new WolletDescriptor(`ct(elip151,${publicDescriptor.split('#')[0]})`)
    return { id: null, result: Promise.resolve(descriptor) }
  }

  /** The user's coins of the given assets, as the extension reports them. */
  async getCoins(assetIds: string[]): Promise<WalletCoin[]> {
    const provider = this.requireProvider()
    const results = await this.waitForResponse(
      Promise.all(
        [...new Set(assetIds)].map(assetId =>
          invokeMethod<ExtensionGetUtxosResult>(provider, this.chainId, 'getUTXOs', {
            assetId: `${this.chainId}/elip144:${assetId}`,
          }),
        ),
      ),
    )
    if (results.some(result => result.accountIdentifier !== this._id)) {
      throw new ExtensionAccountChangedError(this.name)
    }
    const utxos = results.flatMap(result => result.utxos)
    this.coins = new Map(utxos.map(utxo => [outpointKey(utxo.txid, utxo.vout), utxo]))
    return utxos.map(toWalletCoin)
  }

  async signPset(pset: Pset): Promise<WalletRequest<Pset>> {
    const provider = this.requireProvider()
    if (!this.firstAddress) throw new Error(`${this.name} wallet address is not loaded`)
    const firstAddress = new Address(this.firstAddress.address).toUnconfidential()
    const firstScriptHex = bytesToHex(firstAddress.scriptPubkey().bytes())

    const signInputs = pset.inputs().flatMap((input, index) => {
      const coin = this.coins.get(
        outpointKey(input.previousTxid().toString(), input.previousVout()),
      )
      const address = (() => {
        if (coin) return coin.address
        const script = input.previousScriptPubkey()
        if (script && bytesToHex(script.bytes()) === firstScriptHex) return firstAddress.toString()
        return null
      })()
      return address ? [{ index, address, sighashTypes: [SIGHASH_ALL] }] : []
    })
    if (signInputs.length === 0) {
      throw new Error(`The transaction has no ${this.name} wallet inputs`)
    }

    const params: ExtensionSignPsetParams = { pset: pset.toString(), signInputs, broadcast: false }
    const result = this.waitForResponse(
      invokeMethod<ExtensionSignPsetResult>(provider, this.chainId, 'signPset', params),
    ).then(signed => new Pset(signed.pset))
    return { id: null, result }
  }

  receiveAddress(): string | null {
    return this.firstAddress?.address ?? null
  }

  onAccountSelect(listener: () => void): () => void {
    return this.requireProvider().on({
      event: 'bip122_walletDescriptorChanged',
      listener: ({ data: { chainId: selectedChainId } }) => {
        if (!selectedChainId) listener()
      },
    })
  }

  async getSelectedAccount(): Promise<SelectedAccount> {
    const { scopedProperties } = await getSession(this.requireProvider())
    const selectedAccount = scopedProperties?.[this.chainId]?.[`${this.wallet}_selectedAccount`]
    if (selectedAccount === undefined) return 'unknown'
    if (selectedAccount === null) return 'not-connected'
    return selectedAccount === this._id ? 'current' : 'other-connected'
  }

  async getConnectionStatus(): Promise<ConnectionStatus> {
    return this.provider ? 'ready' : 'disconnected'
  }

  private waitForResponse<T>(request: Promise<T>): Promise<T> {
    const { signal } = this.cancellation
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error(`${this.name} did not respond. Close its window and try again`)),
        RESPONSE_TIMEOUT_MS,
      )
      signal.addEventListener('abort', () => reject(signal.reason), { once: true })
      request.then(resolve, reject).finally(() => clearTimeout(timer))
    })
  }

  private get name(): string {
    return EXTENSION_WALLET_CONFIG[this.wallet].name
  }

  private requireProvider(): ExtensionProvider {
    if (!this.provider) throw new Error(`${this.name} is not connected`)
    return this.provider
  }
}
