/// <reference types="vite/client" />
import type { PlatformApi } from '@shared/types.js'

declare global {
  interface Window {
    notes: PlatformApi
  }
}
