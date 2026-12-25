import type { HTMLAttributes } from 'react'

type KbdProps = HTMLAttributes<HTMLElement>

/** Keycap hint styled to match the Warm Editorial monospace chrome. */
export function Kbd({ className = '', ...props }: KbdProps) {
  return (
    <kbd
      {...props}
      className={[
        'inline-flex shrink-0 items-center rounded border border-border bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] leading-none text-muted-foreground tabular-nums',
        className
      ].join(' ')}
    />
  )
}
