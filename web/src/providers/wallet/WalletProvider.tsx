import { Address, type Pset, Registry, type Transaction, type Wollet } from 'lwk_wasm'
import { useCallback, useEffect, useRef, useState } from 'react'

import { env } from '@/constants/env'
import { NETWORK_CONFIG } from '@/constants/network-config'
import { useSessionStorage } from '@/hooks/useSessionStorage'
import {
  ExtensionAccountChangedError,
  JadeBusyError,
  JadeDisconnectedError,
} from '@/lib/wallet-core/connector/errors'
import { ExtensionConnector } from '@/lib/wallet-core/connector/extension'
import { JadeConnector } from '@/lib/wallet-core/connector/jade'
import { SeedConnector } from '@/lib/wallet-core/connector/seed'
import { SideSwapConnector } from '@/lib/wallet-core/connector/sideswap'
import type { WalletConnector } from '@/lib/wallet-core/connector/types'
import { createCachedWollet, type WalletCache } from '@/lib/wallet-core/store/walletCache'
import { DEFAULT_WALLET_TYPE, type WalletType } from '@/lib/wallet-core/types'
import {
  applyBroadcastTransaction,
  readCoinBalances,
  readWalletBalances,
  reconcilePendingBroadcasts,
  syncBalances,
  type WalletBalances,
} from '@/lib/wallet-core/wallet/sync'
import { createEsploraClient } from '@/lwk'
import { useLwk } from '@/providers/lwk/useLwk'
import { pendingTxToastQueue } from '@/providers/pendingTransactions/pendingTxToastQueue'
import { delay } from '@/utils/async'
import { ErrorHandler } from '@/utils/errorHandler'

import {
  type CachePolicy,
  type ConnectOptions,
  INITIAL_WALLET_STATE,
  type SavedSession,
  type WalletSession,
  type WalletState,
} from './types'
import { WalletContext } from './WalletContext'

const SESSION_STORAGE_KEY = 'wallet_session'
// Assets the app moves; extensions report coins per asset, so these are the ones they're asked for.
const APP_ASSET_IDS = [
  ...new Set([
    NETWORK_CONFIG.collateralAsset.id,
    NETWORK_CONFIG.principalAsset.id,
    NETWORK_CONFIG.protocolFeeAsset.id,
  ]),
]
const BALANCE_POLL_INTERVAL_MS = 60_000
const MIN_SYNC_GAP_MS = 15_000
const CONNECT_RETRY_WINDOW_MS = 5_000
const CONNECT_RETRY_DELAY_MS = 1_000

export function WalletProvider({ children }: { children: React.ReactNode }) {
  const { lwkNetwork, network } = useLwk()

  const sessionRef = useRef<WalletSession | null>(null)
  const connectingRef = useRef(false)
  // Cancels the in-flight SideSwap or extension request, if any.
  const pendingCancelRef = useRef<(() => Promise<void>) | null>(null)
  // Self-broadcast txs not yet confirmed per the indexer — reconciled after every full
  // scan so a stale scan can't silently undo their locally-applied effect.
  const pendingBroadcastsRef = useRef<Map<string, Transaction>>(new Map())
  // Invalidates stale connect() attempts and prevents duplicate disconnect handling.
  const connectionChangeCounterRef = useRef(0)
  // Registry metadata cache for signPset, keyed by the owned-asset set that seeded it.
  const registryRef = useRef<{ key: string; registry: Registry } | null>(null)
  // Throttle state shared by the poll, the focus/visibility handlers and manual syncs.
  const lastSyncAtRef = useRef(0)
  // Overlapping scans on one EsploraClient hang with a wasm aliasing error, so callers share one.
  const syncInFlightRef = useRef<Promise<WalletBalances | null> | null>(null)

  const accountHoldsRef = useRef(0)
  const heldAccountChangeRef = useRef(false)

  const [state, setState] = useState<WalletState>(INITIAL_WALLET_STATE)
  const [savedSession, setSavedSession] = useSessionStorage<SavedSession>(SESSION_STORAGE_KEY)

  const loadBalances = useCallback(
    async (session: WalletSession, attempt: number): Promise<WalletBalances | null> => {
      const { connector } = session
      if (connector.getCoins) {
        const coins = await connector.getCoins(APP_ASSET_IDS)
        if (attempt !== connectionChangeCounterRef.current) return null
        return readCoinBalances(coins)
      }
      await syncBalances(session.wollet, session.esploraClient)
      if (attempt !== connectionChangeCounterRef.current) return null
      const confirmedTxids = reconcilePendingBroadcasts(
        session.wollet,
        pendingBroadcastsRef.current,
      )
      confirmedTxids.forEach(txid => pendingBroadcastsRef.current.delete(txid))
      return readWalletBalances(session.wollet)
    },
    [],
  )

  const loadBalancesShared = useCallback(
    (session: WalletSession, attempt: number): Promise<WalletBalances | null> => {
      if (syncInFlightRef.current) return syncInFlightRef.current
      const promise = loadBalances(session, attempt).finally(() => {
        if (syncInFlightRef.current !== promise) return
        syncInFlightRef.current = null
        lastSyncAtRef.current = Date.now()
      })
      syncInFlightRef.current = promise
      return promise
    },
    [loadBalances],
  )

  const loadInitialBalances = useCallback(
    async (session: WalletSession, attempt: number): Promise<WalletBalances | null> => {
      const deadline = Date.now() + CONNECT_RETRY_WINDOW_MS
      while (true) {
        try {
          return await loadBalances(session, attempt)
        } catch (err) {
          if (
            err instanceof ExtensionAccountChangedError ||
            attempt !== connectionChangeCounterRef.current ||
            Date.now() >= deadline
          ) {
            throw err
          }
          console.warn(err)
          await delay(CONNECT_RETRY_DELAY_MS)
        }
      }
    },
    [loadBalances],
  )

  const endSession = useCallback(
    async ({
      error,
      cachePolicy = 'preserve',
      revoke = error === undefined,
    }: { error?: string; cachePolicy?: CachePolicy; revoke?: boolean } = {}) => {
      connectionChangeCounterRef.current++
      const session = sessionRef.current
      sessionRef.current = null
      // A scan started by the ended session keeps running, and its own bookkeeping is skipped
      // as stale, so it is dropped here or the next session would join it.
      syncInFlightRef.current = null
      // Reset UI immediately. Connector teardown runs in background and may hang if the device
      // was unplugged mid-session.
      session?.connector.disconnect({ revoke }).catch(console.warn)
      setSavedSession(null)
      setState(s => ({
        ...INITIAL_WALLET_STATE,
        usbDeviceDetected: s.usbDeviceDetected,
        error: error ?? null,
        isError: error !== undefined,
      }))
      const cache = session?.cache
      await (cachePolicy === 'clear' ? cache?.clearAndClose() : cache?.close())?.catch(console.warn)
    },
    [setSavedSession],
  )

  // Bump the counter (via endSession) before the network-bound cancel RPC, so the in-flight
  // connect()/signPset() sees it invalidated instead of racing this function's state reset.
  const cancelPendingRequest = useCallback(async () => {
    const cancel = pendingCancelRef.current
    pendingCancelRef.current = null
    await endSession()
    if (cancel) await cancel().catch(console.warn)
  }, [endSession])

  // Permanent Web Serial event listeners — detect USB plug/unplug.
  useEffect(() => {
    if (!('serial' in navigator)) return

    const handleConnect = () => {
      // Clear any prior disconnect error when the user re-plugs the device.
      setState(s => ({ ...s, usbDeviceDetected: true, error: null, isError: false }))
    }
    const handleDisconnect = () => {
      setState(s => ({ ...s, usbDeviceDetected: false }))
      // Covers disconnects during the PIN/unlock flow as well.
      // (waiting on the device's PIN entry) and hasn't set sessionRef.current yet.
      if (sessionRef.current || connectingRef.current) {
        const err = new JadeDisconnectedError()
        ErrorHandler.process(err)
        endSession({ error: err.message }).catch(console.warn)
      }
    }

    navigator.serial.addEventListener('connect', handleConnect)
    navigator.serial.addEventListener('disconnect', handleDisconnect)

    return () => {
      navigator.serial.removeEventListener('connect', handleConnect)
      navigator.serial.removeEventListener('disconnect', handleDisconnect)
    }
  }, [endSession])

  // Poll Jade state while connected — detects PIN lock and physical disconnect.
  useEffect(() => {
    if (state.connectionStatus === 'disconnected') return

    const id = setInterval(() => {
      const session = sessionRef.current
      if (!session || connectingRef.current) return

      session.connector
        .getConnectionStatus()
        .then(status => {
          if (status === 'locked' && state.connectionStatus !== 'locked') {
            // Force a clean reconnect so the PIN flow restarts from scratch.
            endSession().catch(console.warn)
            return
          }
          setState(s => (s.connectionStatus === status ? s : { ...s, connectionStatus: status }))
        })
        .catch((err: unknown) => {
          if (err instanceof JadeBusyError) return
          ErrorHandler.process(err)
          endSession({ error: new JadeDisconnectedError().message }).catch(console.warn)
        })
    }, 3_000)

    return () => clearInterval(id)
  }, [state.connectionStatus, endSession])

  const connect = useCallback(
    async (variant: WalletType, options?: ConnectOptions) => {
      if (sessionRef.current !== null || connectingRef.current) return
      connectingRef.current = true
      const attempt = ++connectionChangeCounterRef.current

      const useSideSwap = options?.sideswap === true
      const extension = options?.extension
      const isExternalWallet = useSideSwap || extension !== undefined
      // seedMnemonic is a runtime choice from the demo-mode seed connect form; falling back to
      // VITE_DEBUG_MNEMONIC preserves the existing local-dev auto-connect behavior.
      const mnemonic = isExternalWallet
        ? null
        : options?.seedMnemonic || env.VITE_DEBUG_MNEMONIC || null
      const isJade = !isExternalWallet && mnemonic === null
      const signerType = useSideSwap ? 'sideswap' : (extension ?? (isJade ? 'jade' : 'seed'))
      setState(s => ({ ...s, syncing: true, error: null, isError: false }))

      let connector: WalletConnector | null = null
      // Set once the cache holds the cross-tab persist lock, so an attempt invalidated
      // after that point releases it instead of blocking the next connect.
      let openedCache: WalletCache | null = null
      try {
        if (useSideSwap && !env.VITE_SIDESWAP_WS_URL) {
          throw new Error('VITE_SIDESWAP_WS_URL is not set')
        }

        const walletType: WalletType = isJade ? variant : DEFAULT_WALLET_TYPE

        connector = (() => {
          if (useSideSwap) return new SideSwapConnector(env.VITE_SIDESWAP_WS_URL!)
          if (extension) {
            return new ExtensionConnector(extension, network, options?.resumeOnly === true)
          }
          if (mnemonic === null) return new JadeConnector(lwkNetwork)
          return new SeedConnector(lwkNetwork, mnemonic)
        })()

        if (extension) pendingCancelRef.current = async () => connector?.disconnect()
        await connector.connect()
        // The native 'connect' event only fires for a device that was already paired and
        // got replugged — a fresh pick-and-connect never triggers it.
        setState(s => ({ ...s, usbDeviceDetected: isJade, signerType }))
        const connectionStatus = await connector.getConnectionStatus()

        if (attempt !== connectionChangeCounterRef.current) {
          connector.disconnect().catch(console.warn)
          return
        }

        // Show 'locked' in the UI before getDescriptor() blocks waiting for Jade PIN.
        if (connectionStatus === 'locked') {
          setState(s => ({
            ...s,
            connectionStatus: 'locked',
            connectorId: connector!.id,
            walletType,
          }))
        }

        // resumeOnly: don't start a fresh login request nobody can see if there's no live session.
        if (options?.resumeOnly && connectionStatus !== 'ready') {
          connector.disconnect().catch(console.warn)
          sessionRef.current = null
          setState(s => ({ ...INITIAL_WALLET_STATE, usbDeviceDetected: s.usbDeviceDetected }))
          return
        }

        const request = await connector.getDescriptor(walletType)
        pendingCancelRef.current = request.cancel ?? null
        if (request.id) {
          const appLink = request.appLink ?? null
          setState(s => ({
            ...s,
            pendingRequest: { kind: 'login', requestId: request.id!, appLink },
          }))
          if (appLink) window.location.href = appLink
        }

        const descriptor = await request.result
        pendingCancelRef.current = null
        setState(s => (s.pendingRequest ? { ...s, pendingRequest: null } : s))

        const selectedAccount =
          options?.resumeDescriptor && (await connector.getSelectedAccount?.())
        const isOtherAccountSelected =
          selectedAccount === 'not-connected' ||
          (selectedAccount === 'unknown' && descriptor.toString() !== options?.resumeDescriptor)

        if (attempt !== connectionChangeCounterRef.current) {
          connector.disconnect().catch(console.warn)
          return
        }

        if (isOtherAccountSelected) {
          connector.disconnect().catch(console.warn)
          setState(s => ({ ...INITIAL_WALLET_STATE, usbDeviceDetected: s.usbDeviceDetected }))
          return
        }

        if (connectionStatus === 'locked') {
          setState(s => ({ ...s, connectionStatus: 'disconnected' }))
        }

        const { wollet, cache } = await createCachedWollet(lwkNetwork, network, descriptor)
        openedCache = cache
        const esploraClient = createEsploraClient(lwkNetwork)

        sessionRef.current = { connector, descriptor, wollet, esploraClient, cache }

        const saved: SavedSession = {
          connectorId: connector.id,
          walletType,
          descriptorStr: descriptor.toString(),
          seedMnemonic: mnemonic ?? undefined,
          sideswap: useSideSwap,
          extension,
        }
        setSavedSession(saved)

        const loaded = await loadInitialBalances(sessionRef.current, attempt)
        lastSyncAtRef.current = Date.now()
        if (!loaded) {
          openedCache.close().catch(console.warn)
          return
        }
        const { total: balances, confirmed: confirmedBalances, pending: pendingBalances } = loaded

        const address = wollet.address(0).address()
        const receiveAddress = connector.receiveAddress?.() ?? address.toString()
        const scriptPubkey = address.scriptPubkey().toString()

        setState(s => ({
          ...s,
          connectionStatus: 'ready',
          syncing: false,
          error: null,
          isError: false,
          balances,
          confirmedBalances,
          pendingBalances,
          receiveAddress,
          scriptPubkey,
        }))
      } catch (err) {
        openedCache?.close().catch(console.warn)
        if (attempt !== connectionChangeCounterRef.current) {
          connector?.disconnect().catch(console.warn)
          return
        }
        ErrorHandler.process(err)
        const error = err instanceof Error ? err.message : String(err)
        // Not awaited — same hang risk as in disconnect(): update state immediately
        // instead of gating it behind the connector's own teardown.
        connector?.disconnect().catch(console.warn)
        sessionRef.current = null
        setState(s => ({
          ...INITIAL_WALLET_STATE,
          usbDeviceDetected: s.usbDeviceDetected,
          error,
          isError: true,
        }))
      } finally {
        connectingRef.current = false
      }
    },
    [lwkNetwork, network, setSavedSession, loadInitialBalances],
  )

  const resumeSession = useCallback(async () => {
    if (!savedSession) return
    setState(s => ({ ...s, reconnecting: true }))
    await connect(savedSession.walletType, {
      seedMnemonic: savedSession.seedMnemonic,
      sideswap: savedSession.sideswap,
      extension: savedSession.extension,
      resumeOnly: savedSession.sideswap || savedSession.extension !== undefined,
      resumeDescriptor: savedSession.descriptorStr,
    }).finally(() => setState(s => ({ ...s, reconnecting: false })))
  }, [savedSession, connect])

  const autoResumedRef = useRef(false)
  useEffect(() => {
    if (autoResumedRef.current || !savedSession || state.connectionStatus !== 'disconnected') return
    autoResumedRef.current = true
    resumeSession().catch(() => endSession().catch(console.warn))
  }, [savedSession, state.connectionStatus, resumeSession, endSession])

  const handleAccountChange = useCallback(async () => {
    const connector = sessionRef.current?.connector
    const selectedAccount = await connector?.getSelectedAccount?.()
    if (!selectedAccount || connector !== sessionRef.current?.connector) return
    if (accountHoldsRef.current > 0) {
      heldAccountChangeRef.current = true
      return
    }
    if (selectedAccount === 'current') return

    endSession({ revoke: false }).catch(console.warn)
    if (selectedAccount === 'other-connected') return resumeSession()
    pendingTxToastQueue.add(
      {
        title: 'Wallet disconnected',
        description: 'You switched accounts in your wallet. Connect again to use the new one.',
      },
      { timeout: 6_000 },
    )
  }, [endSession, resumeSession])

  const holdAccount = useCallback(() => {
    accountHoldsRef.current++
    return () => {
      accountHoldsRef.current--
      if (accountHoldsRef.current > 0 || !heldAccountChangeRef.current) return
      heldAccountChangeRef.current = false
      handleAccountChange().catch(console.warn)
    }
  }, [handleAccountChange])

  useEffect(() => {
    if (!savedSession) return
    return sessionRef.current?.connector.onAccountSelect?.(() => {
      handleAccountChange().catch(console.warn)
    })
  }, [savedSession, handleAccountChange])

  useEffect(() => {
    if (state.connectionStatus !== 'ready') return

    const refreshBalances = () => {
      const session = sessionRef.current
      if (!session) return
      // A scan re-downloads the whole history listing even when nothing changed, and a tab
      // activation fires both listeners below, so repeated triggers are collapsed here.
      if (syncInFlightRef.current) return
      if (Date.now() - lastSyncAtRef.current < MIN_SYNC_GAP_MS) return
      loadBalancesShared(session, connectionChangeCounterRef.current)
        .then(balances => {
          if (!balances) return
          const { total, confirmed, pending } = balances

          setState(s => ({
            ...s,
            balances: total,
            confirmedBalances: confirmed,
            pendingBalances: pending,
          }))
        })
        .catch((err: unknown) => {
          if (!(err instanceof ExtensionAccountChangedError)) {
            console.warn(err)
            return
          }
          handleAccountChange().catch(console.warn)
        })
    }

    const id = setInterval(refreshBalances, BALANCE_POLL_INTERVAL_MS)

    const handleVisibility = () => {
      if (document.visibilityState === 'visible') {
        refreshBalances()
      }
    }

    document.addEventListener('visibilitychange', handleVisibility)
    window.addEventListener('focus', refreshBalances)

    return () => {
      clearInterval(id)
      document.removeEventListener('visibilitychange', handleVisibility)
      window.removeEventListener('focus', refreshBalances)
    }
  }, [state.connectionStatus, loadBalancesShared, handleAccountChange])

  const sync = useCallback(async () => {
    const session = sessionRef.current
    if (!session) throw new Error('WalletProvider: not connected')

    setState(s => ({ ...s, syncing: true, error: null }))
    // A manual sync runs regardless of the throttle, but joins a scan already in flight and
    // still feeds the throttle so the poll doesn't repeat the same scan seconds later.
    const attempt = connectionChangeCounterRef.current

    try {
      const loaded = await loadBalancesShared(session, attempt)
      if (!loaded) return
      const { total: balances, confirmed: confirmedBalances, pending: pendingBalances } = loaded

      setState(s => ({ ...s, syncing: false, balances, confirmedBalances, pendingBalances }))
    } catch (err) {
      if (attempt !== connectionChangeCounterRef.current) return
      const error = err instanceof Error ? err.message : String(err)
      setState(s => ({ ...s, syncing: false, error, isError: true }))
      throw err
    }
  }, [loadBalancesShared])

  // Best-effort local UI update — the tx already broadcast successfully regardless of
  // this outcome, so failures here (e.g. a full scan racing this call) must not throw.
  const applyBroadcastTx = useCallback((tx: Transaction) => {
    const session = sessionRef.current
    if (!session || session.connector.getCoins) return

    try {
      const { total, confirmed, pending } = applyBroadcastTransaction(session.wollet, tx)
      pendingBroadcastsRef.current.set(tx.txid().toString(), tx)
      setState(s => ({
        ...s,
        balances: total,
        confirmedBalances: confirmed,
        pendingBalances: pending,
      }))
    } catch (err) {
      console.warn(err)
    }
  }, [])

  /**
   * Embed ELIP-0100 asset metadata (contract + issuance prevout) into the PSET
   * for every registry-registered asset the wallet owns.
   */
  const withAssetContracts = useCallback(
    async (pset: Pset, wollet: Wollet): Promise<Pset> => {
      try {
        const owned = wollet.assetsOwned()
        const key = owned.toString()
        if (registryRef.current?.key !== key) {
          const registry = await Registry.defaultForNetwork(lwkNetwork, owned)
          registryRef.current?.registry.free()
          registryRef.current = { key, registry }
        }
        return registryRef.current.registry.addContracts(pset)
      } catch (error) {
        console.warn('Signing without asset metadata (registry unavailable):', error)
        return pset
      }
    },
    [lwkNetwork],
  )

  const signPset = useCallback(
    async (pset: Pset): Promise<Pset> => {
      const session = sessionRef.current
      if (!session) throw new Error('WalletProvider: not connected')

      const request = await session.connector.signPset(
        await withAssetContracts(pset, session.wollet),
      )
      if (!request.id) return request.result

      pendingCancelRef.current = request.cancel ?? null
      setState(s => ({
        ...s,
        pendingRequest: {
          kind: 'sign',
          requestId: request.id!,
          appLink: request.appLink ?? null,
        },
      }))

      try {
        return await request.result
      } finally {
        pendingCancelRef.current = null
        setState(s => (s.pendingRequest ? { ...s, pendingRequest: null } : s))
      }
    },
    [withAssetContracts],
  )

  const getReceiveAddress = useCallback(
    async (): Promise<string | null> =>
      sessionRef.current?.connector.receiveAddress?.() ?? state.receiveAddress,
    [state.receiveAddress],
  )

  const getChangeAddress = useCallback(async (): Promise<Address> => {
    const session = sessionRef.current
    if (!session) throw new Error('WalletProvider: not connected')
    const walletAddress = session.connector.receiveAddress?.()
    return walletAddress ? new Address(walletAddress) : session.wollet.change().address()
  }, [])

  const verifyReceiveAddress = useCallback(async (): Promise<string> => {
    const session = sessionRef.current
    if (!session) throw new Error('WalletProvider: not connected')
    if (session.connector.receiveAddress) return getReceiveAddress().then(String)
    if (!session.connector.getVerifiedReceiveAddress) {
      return session.wollet.address(0).address().toString()
    }

    return session.connector.getVerifiedReceiveAddress(
      state.walletType ?? DEFAULT_WALLET_TYPE,
      session.wollet,
    )
  }, [state.walletType, getReceiveAddress])

  const getBlindedWalletUtxos = useCallback(async () => {
    const session = sessionRef.current

    if (!session) {
      throw new Error('WalletProvider: not connected')
    }

    if (session.connector.getCoins) return session.connector.getCoins(APP_ASSET_IDS)
    // LWK returns blinded UTXOs, which are spendable by LWK
    return session.wollet.utxos()
  }, [])

  const getWollet = useCallback(async (): Promise<Wollet> => {
    const session = sessionRef.current
    if (!session) throw new Error('WalletProvider: not connected')

    return session.wollet
  }, [])

  return (
    <WalletContext.Provider
      value={{
        ...state,
        isReady: state.connectionStatus === 'ready',
        connect,
        cancelPendingRequest,
        disconnect: endSession,
        syncWallet: sync,
        applyBroadcastTransaction: applyBroadcastTx,
        signPset,
        holdAccount,
        getReceiveAddress,
        getChangeAddress,
        verifyReceiveAddress,
        getWollet,
        getBlindedWalletUtxos,
      }}
    >
      {children}
    </WalletContext.Provider>
  )
}
