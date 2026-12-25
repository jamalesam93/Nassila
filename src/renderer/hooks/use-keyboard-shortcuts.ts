import { useEffect } from 'react'
import { APP_MENU_COMMANDS } from '../../shared/app-menu-commands'
import { useShellStore } from '../stores/shell-store'
import { useAppCommands } from './use-app-commands'

export function useKeyboardShortcuts(): void {
  const { executeCommand } = useAppCommands()

  useEffect(() => {
    function handler(e: KeyboardEvent): void {
      const ctrl = e.ctrlKey || e.metaKey
      const key = e.key.toLowerCase()

      if (ctrl && key === 'k' && !e.shiftKey) {
        e.preventDefault()
        useShellStore.getState().toggleCommandPalette()
        return
      }

      if (ctrl && e.shiftKey && key === 'f') {
        e.preventDefault()
        const shell = useShellStore.getState()
        if (!shell.focusMode && shell.appSurface !== 'loop') {
          shell.setAppSurface('loop')
        }
        shell.toggleFocusMode()
        return
      }

      if (e.key === 'Escape') {
        const shell = useShellStore.getState()
        const anyOverlayOpen =
          shell.commandPaletteOpen ||
          shell.settingsModalOpen ||
          shell.aboutModalOpen ||
          shell.sanadSetupOpen
        if (shell.focusMode && !anyOverlayOpen) {
          e.preventDefault()
          shell.setFocusMode(false)
          return
        }
      }

      if (ctrl && key === 'z' && !e.shiftKey) {
        e.preventDefault()
        void executeCommand(APP_MENU_COMMANDS.UNDO)
      }

      if (ctrl && ((key === 'z' && e.shiftKey) || key === 'y')) {
        e.preventDefault()
        void executeCommand(APP_MENU_COMMANDS.REDO)
      }

      if (ctrl && key === 'i') {
        e.preventDefault()
        void executeCommand(APP_MENU_COMMANDS.IMPORT_REFERENCES)
      }

      if (ctrl && key === 'e') {
        e.preventDefault()
        void executeCommand(
          e.shiftKey ? APP_MENU_COMMANDS.EXPORT_CSL_JSON : APP_MENU_COMMANDS.EXPORT_BIBLIOGRAPHY
        )
      }

      if (ctrl && e.shiftKey && key === 'a') {
        e.preventDefault()
        void executeCommand(APP_MENU_COMMANDS.RUN_AUTOCORRECT)
      }

      if (ctrl && e.shiftKey && key === 'd') {
        e.preventDefault()
        void executeCommand(APP_MENU_COMMANDS.FIND_MISSING_DOIS)
      }

      if (ctrl && e.shiftKey && key === 'v') {
        e.preventDefault()
        void executeCommand(APP_MENU_COMMANDS.VERIFY_ONLINE)
      }
    }

    window.addEventListener('keydown', handler)
    return () => window.removeEventListener('keydown', handler)
  }, [executeCommand])
}
