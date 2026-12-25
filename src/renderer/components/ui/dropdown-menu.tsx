import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
  type RefObject
} from 'react'
import { createPortal } from 'react-dom'
import { LuChevronDown } from 'react-icons/lu'
import { Icon } from './icon'

const VIEWPORT_PAD = 8
const DropdownCloseContext = createContext<() => void>(() => {})

interface DropdownMenuProps {
  label: ReactNode
  children: ReactNode
  align?: 'start' | 'end' | 'center'
  disabled?: boolean
}

export function DropdownMenu({
  label,
  children,
  align = 'start',
  disabled = false
}: DropdownMenuProps) {
  const [open, setOpen] = useState(false)
  const rootRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const menuId = useId()

  useEffect(() => {
    if (!open) return
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node | null
      if (rootRef.current?.contains(target) || panelRef.current?.contains(target)) {
        return
      }
      setOpen(false)
      triggerRef.current?.focus()
    }
    document.addEventListener('pointerdown', onPointerDown, true)
    return () => document.removeEventListener('pointerdown', onPointerDown, true)
  }, [open])

  const close = useCallback(() => {
    setOpen(false)
    triggerRef.current?.focus()
  }, [])

  return (
    <div ref={rootRef} className="relative">
      <button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        aria-expanded={open}
        aria-haspopup="menu"
        aria-controls={open ? menuId : undefined}
        className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-border bg-surface-elevated px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50"
        onClick={() => setOpen((v) => !v)}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' && !open) {
            e.preventDefault()
            setOpen(true)
          }
        }}
      >
        {label}
        <Icon icon={LuChevronDown} size={12} className="opacity-70" />
      </button>
      {open ? (
        <DropdownCloseContext.Provider value={close}>
          <DropdownMenuPanel
            id={menuId}
            align={align}
            triggerRef={triggerRef}
            panelRef={panelRef}
            onClose={close}
          >
            {children}
          </DropdownMenuPanel>
        </DropdownCloseContext.Provider>
      ) : null}
    </div>
  )
}

function DropdownMenuPanel({
  id,
  align,
  triggerRef,
  panelRef,
  onClose,
  children
}: {
  id: string
  align: 'start' | 'end' | 'center'
  triggerRef: RefObject<HTMLButtonElement | null>
  panelRef: RefObject<HTMLDivElement | null>
  onClose: () => void
  children: ReactNode
}) {
  const [style, setStyle] = useState<CSSProperties>({
    position: 'fixed',
    top: 0,
    left: 0,
    zIndex: 250,
    visibility: 'hidden'
  })

  const reposition = useCallback(() => {
    const trigger = triggerRef.current
    const panel = panelRef.current
    if (!trigger || !panel) return

    const tRect = trigger.getBoundingClientRect()
    const pRect = panel.getBoundingClientRect()
    const isRtl = typeof document !== 'undefined' && document.documentElement.dir === 'rtl'
    const vw = window.innerWidth
    const vh = window.innerHeight

    let top = tRect.bottom + 4
    if (top + pRect.height > vh - VIEWPORT_PAD && tRect.top - pRect.height - 4 >= VIEWPORT_PAD) {
      top = tRect.top - pRect.height - 4
    }

    let left = tRect.left
    if (align === 'center') {
      left = tRect.left + tRect.width / 2 - pRect.width / 2
    } else if ((align === 'end' && !isRtl) || (align === 'start' && isRtl)) {
      left = tRect.right - pRect.width
    }

    left = Math.max(VIEWPORT_PAD, Math.min(left, vw - pRect.width - VIEWPORT_PAD))

    setStyle({
      position: 'fixed',
      top,
      left,
      zIndex: 250,
      visibility: 'visible'
    })
  }, [align, panelRef, triggerRef])

  useLayoutEffect(() => {
    reposition()
    window.addEventListener('scroll', reposition, true)
    window.addEventListener('resize', reposition)
    return () => {
      window.removeEventListener('scroll', reposition, true)
      window.removeEventListener('resize', reposition)
    }
  }, [reposition])

  useEffect(() => {
    panelRef.current?.querySelector<HTMLElement>('[role="menuitem"]:not([disabled])')?.focus()
  }, [panelRef])

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const items = panelRef.current?.querySelectorAll<HTMLElement>(
      '[role="menuitem"]:not([disabled])'
    )
    if (!items?.length) return
    const list = Array.from(items)
    const idx = list.indexOf(document.activeElement as HTMLElement)

    if (e.key === 'Escape') {
      e.preventDefault()
      onClose()
      return
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      list[(idx + 1) % list.length]?.focus()
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault()
      list[(idx <= 0 ? list.length : idx) - 1]?.focus()
    }
    if (e.key === 'Home') {
      e.preventDefault()
      list[0]?.focus()
    }
    if (e.key === 'End') {
      e.preventDefault()
      list[list.length - 1]?.focus()
    }
  }

  if (typeof document === 'undefined') return null

  return createPortal(
    <div
      ref={panelRef}
      id={id}
      role="menu"
      tabIndex={-1}
      style={style}
      onKeyDown={onKeyDown}
      className="min-w-[11rem] rounded-lg border border-border bg-popover p-1 shadow-lg"
    >
      {children}
    </div>,
    document.body
  )
}

interface DropdownMenuItemProps {
  children: ReactNode
  disabled?: boolean
  destructive?: boolean
  onSelect: () => void
}

export function DropdownMenuItem({
  children,
  disabled,
  destructive,
  onSelect
}: DropdownMenuItemProps) {
  const close = useContext(DropdownCloseContext)
  return (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      className={`block w-full rounded-md px-2.5 py-1.5 text-start text-xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${
        destructive
          ? 'text-destructive hover:bg-destructive/10 disabled:opacity-40'
          : 'hover:bg-accent disabled:opacity-40'
      }`}
      onClick={() => {
        if (disabled) return
        onSelect()
        close()
      }}
    >
      {children}
    </button>
  )
}

export function DropdownMenuSeparator() {
  return <div className="my-1 h-px bg-border" role="separator" />
}
