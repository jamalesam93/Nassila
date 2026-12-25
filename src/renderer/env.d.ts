/// <reference types="vite/client" />

import type { DesktopApi, NativeExtractionBundle } from '../shared/desktop-api'

export type { NativeExtractionBundle }

declare global {
  interface Window {
    api: DesktopApi
  }
}
