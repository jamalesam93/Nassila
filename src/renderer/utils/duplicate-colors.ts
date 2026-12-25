export const DUPLICATE_COLOR_COUNT = 6

const DUPLICATE_PALETTE = [
  {
    row: 'border-s-2 border-dup-1 bg-dup-1-soft/70',
    card: 'border-s-2 border-dup-1 bg-dup-1-soft/60',
    text: 'text-dup-1',
    chip: 'bg-dup-1-soft text-dup-1'
  },
  {
    row: 'border-s-2 border-dup-2 bg-dup-2-soft/70',
    card: 'border-s-2 border-dup-2 bg-dup-2-soft/60',
    text: 'text-dup-2',
    chip: 'bg-dup-2-soft text-dup-2'
  },
  {
    row: 'border-s-2 border-dup-3 bg-dup-3-soft/70',
    card: 'border-s-2 border-dup-3 bg-dup-3-soft/60',
    text: 'text-dup-3',
    chip: 'bg-dup-3-soft text-dup-3'
  },
  {
    row: 'border-s-2 border-dup-4 bg-dup-4-soft/70',
    card: 'border-s-2 border-dup-4 bg-dup-4-soft/60',
    text: 'text-dup-4',
    chip: 'bg-dup-4-soft text-dup-4'
  },
  {
    row: 'border-s-2 border-dup-5 bg-dup-5-soft/70',
    card: 'border-s-2 border-dup-5 bg-dup-5-soft/60',
    text: 'text-dup-5',
    chip: 'bg-dup-5-soft text-dup-5'
  },
  {
    row: 'border-s-2 border-dup-6 bg-dup-6-soft/70',
    card: 'border-s-2 border-dup-6 bg-dup-6-soft/60',
    text: 'text-dup-6',
    chip: 'bg-dup-6-soft text-dup-6'
  }
] as const

export function duplicateColors(index: number) {
  return DUPLICATE_PALETTE[index % DUPLICATE_PALETTE.length]
}
