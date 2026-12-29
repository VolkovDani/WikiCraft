import { t as tr } from '../i18n'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Trash2 } from 'lucide-react'
import { api } from '../api'
import { autoColor, COLOR_NAMES, LABEL_COLORS } from '../labelColors'
import { ErrorBox, Modal, Spinner, useToast } from '../ui'

interface Option {
  value: string
  /** the colour chosen for it; null: the usual one */
  color: string | null
  /** the pages with it, and how many of them the reader may edit */
  pages: number
  editable: number
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

/** The values of a select or multi-select property in a space: their colours, and their names on
 *  all the pages that have them. */
export function PropertyOptions({ space, property, onClose }: { space: string; property: string; onClose: () => void }) {
  const qc = useQueryClient()
  const toast = useToast()
  const path = `/spaces/${space}/properties/options`
  const queryKey = ['property-options', space, property.toLowerCase()]
  const q = useQuery({ queryKey, queryFn: () => api.get<Option[]>(`${path}?property=${encodeURIComponent(property)}`), staleTime: 0 })
  const [busy, setBusy] = useState(false)
  const close = useRef(onClose)
  close.current = onClose
  useEffect(() => {
    // before the page or a preview below, which would close as well
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      close.current()
    }
    document.addEventListener('keydown', key, true)
    return () => document.removeEventListener('keydown', key, true)
  }, [])

  const run = async (work: () => Promise<unknown>) => {
    if (busy) return false
    setBusy(true)
    try {
      await work()
      return true
    } catch (e) {
      toast(e instanceof Error ? e.message : tr('error'))
      return false
    } finally {
      await Promise.all([queryKey, ['space-properties', space], ['report-props'], ['page']].map((k) => qc.invalidateQueries({ queryKey: k })))
      setBusy(false)
    }
  }
  const change = (o: Option, to: string | null, color?: string) => run(async () => {
    const { changed } = await api.post<{ changed: number }>(path, { property, value: o.value, to, color })
    toast(tr('Pages changed: {count}', { count: changed }))
  })
  /** What happens to the pages that the reader may not edit. */
  const kept = (o: Option) => (o.pages > o.editable ? `\n\n${tr('Pages that you can’t edit keep it: {count}', { count: o.pages - o.editable })}` : '')
  const rename = (o: Option, to: string) => {
    const other = (q.data ?? []).find((x) => x !== o && same(x.value, to))
    const ask = other
      ? tr('“{to}” is already in use. Turn “{name}” into “{to}”? Pages that change: {count}. The two can’t be told apart afterwards.', { name: o.value, to: other.value, count: o.editable })
      : tr('Rename “{name}” to “{to}”? Pages that change: {count}', { name: o.value, to, count: o.editable })
    if (!confirm(ask + kept(o))) return Promise.resolve(false)
    // a new name would have another usual colour
    return change(o, other?.value ?? to, other ? undefined : o.color ?? autoColor(o.value))
  }
  const remove = (o: Option) => {
    if (confirm(tr('Remove “{name}” from all pages that have it? Pages that change: {count}', { name: o.value, count: o.editable }) + kept(o))) void change(o, null)
  }

  return createPortal(
    <Modal title={tr('Options of “{property}”', { property })} onClose={onClose} width={520}>
      <p className="faint small" style={{ marginTop: 0 }}>{tr('Changes apply to all pages of this space that you can edit. Filters and views of reports that name a value aren’t changed.')}</p>
      {q.isLoading && <Spinner />}
      {q.error && <ErrorBox error={q.error} />}
      {q.data?.length === 0 && <p>{tr('No page of this space has a value for this property.')}</p>}
      <div className="prop-options">
        {q.data?.map((o) => (
          <OptionRow
            key={o.value}
            option={o}
            busy={busy}
            onColor={(color) => void run(() => api.put(path, { property, value: o.value, color }))}
            onRename={(to) => rename(o, to)}
            onRemove={() => remove(o)}
          />
        ))}
      </div>
    </Modal>,
    document.body,
  )
}

function OptionRow({ option: o, busy, onColor, onRename, onRemove }: { option: Option; busy: boolean; onColor: (color: string) => void; onRename: (to: string) => Promise<boolean>; onRemove: () => void }) {
  const [name, setName] = useState(o.value)
  const input = useRef<HTMLInputElement>(null)
  const color = o.color ?? autoColor(o.value)
  const next = name.trim().replace(/\s+/g, ' ')
  const changed = name !== o.value && !!next && next !== o.value
  const submit = () => { if (changed && !busy) void onRename(next) }
  return (
    <div className="prop-option" role="group" aria-label={o.value}>
      <span className="board-swatch" data-color={color} title={COLOR_NAMES[color]}>
        <select aria-label={tr('Colour of “{name}”', { name: o.value })} value={color} disabled={busy} onChange={(e) => onColor(e.target.value)}>
          {LABEL_COLORS.map((c) => <option key={c} value={c}>{COLOR_NAMES[c]}</option>)}
        </select>
      </span>
      <input
        ref={input}
        className="input"
        aria-label={tr('Name of “{name}”', { name: o.value })}
        maxLength={200}
        value={name}
        readOnly={!o.editable}
        onChange={(e) => setName(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter' && !e.nativeEvent.isComposing) { e.preventDefault(); submit() } }}
      />
      {changed ? (
        <>
          <button type="button" className="btn btn-primary btn-sm" disabled={busy} onClick={submit}>{tr('Rename')}</button>
          <button type="button" className="btn btn-sm" onClick={() => { setName(o.value); input.current?.focus() }}>{tr('Cancel')}</button>
        </>
      ) : (
        <>
          <span className="faint small">{tr('{count} pages', { count: o.pages })}</span>
          <button type="button" className="icon-btn" title={tr('Remove from all pages…')} aria-label={tr('Remove “{name}” from all pages…', { name: o.value })} disabled={busy || !o.editable} onClick={onRemove}><Trash2 size={15} /></button>
        </>
      )}
    </div>
  )
}
