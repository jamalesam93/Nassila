import { useEffect } from 'react'
import { loadPresets, savePresets } from '../engine/target'
import AboutModal from './components/AboutModal'
import SanadSetupModal from './components/SanadSetupModal'
import SettingsModal from './components/SettingsModal'
import StatusBar from './components/StatusBar'
import AppHeader from './components/shell/AppHeader'
import AppRail from './components/shell/AppRail'
import CommandPalette from './components/shell/CommandPalette'
import FocusModeBar from './components/shell/FocusModeBar'
import ConfirmDialog from './components/ui/confirm-dialog'
import ToastContainer from './components/ui/toast'
import WorkerShell from './components/workers/WorkerShell'
import { useAppCommands } from './hooks/use-app-commands'
import { useDirtyCloseGuard } from './hooks/use-dirty-close-guard'
import { useKeyboardShortcuts } from './hooks/use-keyboard-shortcuts'
import { useNetworkStatus } from './hooks/use-network-status'
import { usePredatoryListLifecycle } from './hooks/use-predatory-list-sync'
import { useTaskNotifier } from './hooks/use-task-notifier'
import { readStoredLocale } from './i18n/config'
import { useAppSettingsStore } from './stores/app-settings-store'
import { useCitationStore } from './stores/citation-store'
import { useShellStore } from './stores/shell-store'
import { useThemeStore } from './stores/theme-store'

export default function App() {
  const initializeTheme = useThemeStore((s) => s.initialize)
  const hydrateAppSettings = useShellStore((s) => s.hydrateAppSettings)
  const focusMode = useShellStore((s) => s.focusMode)
  const initializeAppSettings = useAppSettingsStore((s) => s.initialize)
  const { executeCommand } = useAppCommands()

  useTaskNotifier()
  useDirtyCloseGuard()

  useEffect(() => {
    void initializeTheme()
  }, [initializeTheme])

  useEffect(() => {
    const lang = readStoredLocale()
    if (window.api?.setMenuLocale) {
      void window.api.setMenuLocale(lang)
    }
    void hydrateAppSettings()
    void initializeAppSettings()
  }, [hydrateAppSettings, initializeAppSettings])

  useEffect(() => {
    let cancelled = false

    void loadPresets()
      .then((presets) => {
        if (!cancelled) {
          useCitationStore.getState().setPresets(presets)
        }
      })
      .catch(() => {})

    const unsubscribe = useCitationStore.subscribe((state, previousState) => {
      if (state.presets !== previousState.presets) {
        void savePresets(state.presets).catch(() => {})
      }
    })

    return () => {
      cancelled = true
      unsubscribe()
    }
  }, [])

  useKeyboardShortcuts()
  useNetworkStatus()
  usePredatoryListLifecycle()

  useEffect(() => {
    return window.api?.onMenuCommand((command) => {
      void executeCommand(command)
    })
  }, [executeCommand])

  // Open target="_blank" HTTPS links in the OS default browser under Tauri WebView2.
  useEffect(() => {
    const openExternal = window.api?.openExternalUrl
    if (!openExternal) return
    const onClick = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null
      const anchor = target?.closest?.('a[href]') as HTMLAnchorElement | null
      if (!anchor || anchor.target !== '_blank') return
      const href = anchor.getAttribute('href')?.trim() ?? ''
      if (!href.startsWith('https://')) return
      e.preventDefault()
      void openExternal(href).catch(() => {})
    }
    document.addEventListener('click', onClick)
    return () => document.removeEventListener('click', onClick)
  }, [])

  return (
    <div className="flex h-screen overflow-hidden bg-background text-foreground">
      {!focusMode ? <AppRail /> : null}

      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        {!focusMode ? <AppHeader /> : null}

        <main className="flex min-h-0 flex-1 overflow-hidden">
          <WorkerShell />
        </main>

        {!focusMode ? <StatusBar /> : null}
      </div>

      {focusMode ? <FocusModeBar /> : null}
      <CommandPalette />
      <AboutModal />
      <SanadSetupModal />
      <SettingsModal />
      <ConfirmDialog />
      <ToastContainer />
    </div>
  )
}
