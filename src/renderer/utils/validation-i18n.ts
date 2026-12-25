import type { TFunction } from 'i18next'

const MESSAGE_KEY_MAP: Record<string, string> = {
  'Missing title': 'validationMessages.missingTitle',
  'No authors listed': 'validationMessages.noAuthors',
  'Missing publication date': 'validationMessages.missingDate',
  'Journal article missing journal name': 'validationMessages.missingJournal',
  'Missing publisher': 'validationMessages.missingPublisher',
  'Missing DOI': 'validationMessages.missingDoi',
  'Missing URL': 'validationMessages.missingUrl',
  'Invalid DOI format': 'validationMessages.invalidDoi',
  'Missing volume': 'validationMessages.missingVolume',
  'Missing page numbers': 'validationMessages.missingPages'
}

/** Localizes deterministic validator messages while preserving unknown/dynamic messages verbatim. */
export function translateValidationMessage(message: string, t: TFunction): string {
  const key = MESSAGE_KEY_MAP[message]
  if (!key) return message
  return t(key, { defaultValue: message })
}
