import humidIconUrl from '@/assets/wallets/humid.svg'
import jettyIconUrl from '@/assets/wallets/jetty.svg'
import { ExternalLink } from '@/constants/links'

interface ExtensionWalletConfig {
  name: string
  iconUrl: string
  install: { hint: string; linkLabel: string; href: string }
}

export const EXTENSION_WALLET_CONFIG = {
  humid: {
    name: 'Humid',
    iconUrl: humidIconUrl,
    install: {
      hint: 'Download the latest release from GitHub, unzip it and add it with Load unpacked in chrome://extensions (Developer mode on). Then reload this page.',
      linkLabel: 'Download from GitHub',
      href: ExternalLink.HumidReleases,
    },
  },
  jetty: {
    name: 'Jetty',
    iconUrl: jettyIconUrl,
    install: {
      hint: 'Add the extension from the Chrome Web Store and set up your wallet. Then reload this page.',
      linkLabel: 'Open Chrome Web Store',
      href: ExternalLink.JettyChromeStore,
    },
  },
} satisfies Record<string, ExtensionWalletConfig>

export type ExtensionWallet = keyof typeof EXTENSION_WALLET_CONFIG

export const EXTENSION_WALLETS = Object.keys(EXTENSION_WALLET_CONFIG) as ExtensionWallet[]

export function isExtensionWallet(value: string | null): value is ExtensionWallet {
  return value !== null && Object.hasOwn(EXTENSION_WALLET_CONFIG, value)
}
