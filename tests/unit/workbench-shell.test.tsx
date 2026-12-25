// @vitest-environment jsdom

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import App from '../../src/renderer/App'
import { useCitationStore } from '../../src/renderer/stores/citation-store'
import { useManuscriptAuditStore } from '../../src/renderer/stores/manuscript-audit-store'
import { useShellStore } from '../../src/renderer/stores/shell-store'
import bundledPredatory from '../../src/engine/predatory/data.json'
import type { ElectronApi } from '../../src/preload'

function createApiMock(): ElectronApi {
  const b = bundledPredatory as {
    version: string
    sourceUrl: string
    journals: unknown[]
    publishers: unknown[]
  }
  return {
    openFileDialog: vi.fn().mockResolvedValue(null),
    saveFileDialog: vi.fn().mockResolvedValue(null),
    readFile: vi.fn().mockResolvedValue(''),
    readFileBinary: vi.fn().mockResolvedValue(new ArrayBuffer(0)),
    writeFile: vi.fn().mockResolvedValue(undefined),
    loadPresets: vi.fn().mockResolvedValue([]),
    savePresets: vi.fn().mockResolvedValue(undefined),
    loadSettings: vi.fn().mockResolvedValue({}),
    saveSettings: vi.fn().mockResolvedValue(undefined),
    getSystemTheme: vi.fn().mockResolvedValue('light'),
    setNativeTheme: vi.fn().mockResolvedValue(undefined),
    onSystemThemeChanged: vi.fn().mockReturnValue(() => {}),
    onMenuCommand: vi.fn().mockReturnValue(() => {}),
    checkNetwork: vi.fn().mockResolvedValue('online'),
    unpaywall: vi.fn().mockResolvedValue(null),
    europePmcJatsByPmcid: vi.fn(),
    fetchOaUrl: vi.fn(),
    isEncryptionAvailable: vi.fn().mockResolvedValue(false),
    hasLlmKey: vi.fn().mockResolvedValue(false),
    setLlmKey: vi.fn().mockResolvedValue(undefined),
    clearLlmKey: vi.fn().mockResolvedValue(undefined),
    llmChat: vi.fn().mockResolvedValue(''),
    loadManuscriptAuditPrefs: vi.fn().mockResolvedValue({ version: 1 }),
    saveManuscriptAuditPrefs: vi.fn().mockResolvedValue(undefined),
    listTemplates: vi.fn().mockResolvedValue([]),
    saveTemplate: vi.fn().mockResolvedValue(undefined),
    deleteTemplate: vi.fn().mockResolvedValue(undefined),
    getAppAbout: vi.fn().mockResolvedValue({ name: 'Nassila', version: '3.0.0' }),
    setMenuLocale: vi.fn().mockResolvedValue(undefined),
    predatory: {
      getList: vi.fn().mockResolvedValue(bundledPredatory),
      getStatus: vi.fn().mockResolvedValue({
        version: b.version,
        sourceUrl: b.sourceUrl,
        fetchedAt: null,
        lastCheckedAt: null,
        lastNetworkAttemptAt: null,
        etag: null,
        entryCount: b.journals.length + b.publishers.length,
        origin: 'bundled',
        updateAvailablePending: false,
        remoteFingerprint: null
      }),
      checkForUpdates: vi.fn().mockResolvedValue({
        upToDate: true,
        remoteVersion: null,
        localVersion: b.version,
        updateAvailable: false
      }),
      applyUpdate: vi.fn().mockRejectedValue(new Error('not mocked'))
    }
  }
}

beforeEach(() => {
  window.api = createApiMock()
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn()
    }))
  })
  useShellStore.setState({
    appSurface: 'loop',
    focusMode: false,
    commandPaletteOpen: false,
    aboutModalOpen: false,
    settingsModalOpen: false,
    sanadSetupOpen: false
  })
  useCitationStore.setState({ citations: [], networkStatus: 'online' })
  useManuscriptAuditStore.setState({ rawManuscriptText: '', report: null, step: 'idle' })
})

afterEach(() => {
  cleanup()
})

describe('Nassila 3.0.0 workbench shell', () => {
  it('switches workspace surfaces via AppRail navigation', async () => {
    await act(async () => {
      render(<App />)
    })

    expect(useShellStore.getState().appSurface).toBe('loop')
    const bibButton = screen.getByRole('button', { name: 'Bibliography' })
    act(() => {
      fireEvent.click(bibButton)
    })
    expect(useShellStore.getState().appSurface).toBe('bibliography')
    expect(bibButton.getAttribute('aria-current')).toBe('page')
  })

  it('opens CommandPalette on Ctrl+K, filters commands, runs on Enter, and closes on Escape', async () => {
    await act(async () => {
      render(<App />)
    })

    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true }))
    })
    const input = await screen.findByPlaceholderText(/Search commands/i)
    expect(useShellStore.getState().commandPaletteOpen).toBe(true)

    act(() => {
      fireEvent.change(input, { target: { value: 'Bibliography' } })
    })
    act(() => {
      fireEvent.keyDown(input, { key: 'Enter' })
    })
    expect(useShellStore.getState().commandPaletteOpen).toBe(false)
    expect(useShellStore.getState().appSurface).toBe('bibliography')

    // Open again and dismiss with Escape
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true }))
    })
    const dialog = await screen.findByRole('dialog', { name: /Command palette/i })
    act(() => {
      fireEvent.keyDown(dialog, { key: 'Escape' })
    })
    expect(useShellStore.getState().commandPaletteOpen).toBe(false)
  })

  it('toggles Focus Mode with Ctrl+Shift+F and exits on Escape', async () => {
    await act(async () => {
      render(<App />)
    })

    expect(screen.getByRole('complementary', { name: /Workspace navigation/i })).toBeTruthy()
    expect(screen.getByRole('banner')).toBeTruthy()

    act(() => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'F', ctrlKey: true, shiftKey: true })
      )
    })

    expect(useShellStore.getState().focusMode).toBe(true)
    expect(screen.queryByRole('complementary', { name: /Workspace navigation/i })).toBeNull()
    expect(screen.queryByRole('banner')).toBeNull()
    expect(screen.getByRole('button', { name: /Exit focus/i })).toBeTruthy()

    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(useShellStore.getState().focusMode).toBe(false)
    expect(screen.getByRole('banner')).toBeTruthy()
  })

  it('switches Editorial Studio tabs (Manuscript / Sources table / Visuals & tables) and collapses sidebar', async () => {
    await act(async () => {
      render(<App />)
    })

    const tableTab = screen.getByRole('tab', { name: /Sources table/i })
    act(() => {
      fireEvent.click(tableTab)
    })
    expect(useShellStore.getState().loopTab).toBe('table')
    expect(screen.getByText('No audited sources yet')).toBeTruthy()

    const visualsTab = screen.getByRole('tab', { name: /Visuals & tables/i })
    act(() => {
      fireEvent.click(visualsTab)
    })
    expect(useShellStore.getState().loopTab).toBe('visuals')
    expect(screen.getByText('No visual or table evidence yet')).toBeTruthy()

    const collapseBtn = screen.getByRole('button', { name: /Toggle sidebar/i })
    act(() => {
      fireEvent.click(collapseBtn)
    })
    expect(useShellStore.getState().sidebarCollapsed).toBe(true)
  })

  it('portals the Bibliography More dropdown menu visibly into document.body', async () => {
    useShellStore.setState({ appSurface: 'bibliography' })
    await act(async () => {
      render(<App />)
    })

    const moreBtn = screen.getByRole('button', { name: /More/i })
    act(() => {
      fireEvent.click(moreBtn)
    })

    const menu = screen.getByRole('menu')
    expect(menu.parentElement).toBe(document.body)
    expect(screen.getByRole('menuitem', { name: /Autocorrect/i })).toBeTruthy()
    expect(screen.getByRole('menuitem', { name: /Find DOIs/i })).toBeTruthy()
  })
})
