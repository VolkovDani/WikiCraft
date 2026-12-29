import { t as tr } from '../i18n'
import { useEffect, useMemo, useRef, useState, type ComponentType } from 'react'
import { Link } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { AlignLeft, Calendar, CircleDot, FileText, Hash, Image as ImageIcon, Link2, Paperclip, Plus, Tags, Trash2, Upload, User, X } from 'lucide-react'
import { api, formatDateOnly, type Attachment, type Page, type PageProperty, type PropertyData, type PropertyFile, type PropertyType, type SearchHit } from '../api'
import { Avatar, useToast } from '../ui'

export const PROPERTY_TYPES: { type: PropertyType; label: string; icon: ComponentType<{ size?: number; className?: string }> }[] = [
  { type: 'text', label: tr('Text'), icon: AlignLeft },
  { type: 'select', label: tr('Select'), icon: CircleDot },
  { type: 'multiselect', label: tr('Multi-select'), icon: Tags },
  { type: 'number', label: tr('Number'), icon: Hash },
  { type: 'date', label: tr('Date'), icon: Calendar },
  { type: 'user', label: tr('Person'), icon: User },
  { type: 'url', label: tr('Web address'), icon: Link2 },
  { type: 'page', label: tr('Page'), icon: FileText },
  { type: 'file', label: tr('Files'), icon: Paperclip },
]

const typeInfo = (t: PropertyType) => PROPERTY_TYPES.find((x) => x.type === t) ?? PROPERTY_TYPES[0]

interface KeyUse {
  key: string
  type: PropertyType
  pages: number
  values: string[]
}

/** Same value, same colour (from the theme's callout tones). */
function tone(v: string) {
  let h = 0
  for (const c of v.toLowerCase()) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return ['info', 'note', 'success', 'warning', 'error', 'neutral'][h % 6]
}

/** The look of a label that is in an input or can be picked for it. */
const look = (label: string, colorOf?: (label: string) => string, button = ' prop-chip-btn') =>
  colorOf ? { className: `board-tag${button}`, 'data-color': colorOf(label) } : { className: `prop-chip${button}`, 'data-tone': tone(label) }

/** The labels in a value; a comma separates them in text. No label twice. */
function labelsOf(v: PropertyData) {
  const all = (Array.isArray(v) ? v : String(v ?? '').split(',')).map((l) => l.trim()).filter(Boolean)
  return all.filter((l, i) => all.findIndex((x) => x.toLowerCase() === l.toLowerCase()) === i)
}

interface Person {
  id: string
  /** null: gone */
  name: string | null
}

/** The people in a person property: its value is one id, or a list of them. */
function peopleOf({ value, label, people }: Pick<PageProperty, 'value' | 'label' | 'people'>): Person[] {
  if (Array.isArray(value)) return value.map((id, i) => ({ id, name: people?.[i] ?? null }))
  return value ? [{ id: String(value), name: label }] : []
}

function FileIcon({ file }: { file: PropertyFile }) {
  const Icon = file.mediaType.startsWith('image/') ? ImageIcon : FileText
  return <Icon size={14} aria-hidden="true" />
}

function shortUrl(u: string) {
  try {
    const url = new URL(u)
    if (url.protocol === 'mailto:') return url.pathname
    const path = url.pathname === '/' ? '' : url.pathname
    const s = url.host + path
    return s.length > 48 ? s.slice(0, 47) + '…' : s
  } catch {
    return u
  }
}

/** A property's value, read-only. */
export function PropertyValue({ prop }: { prop: Pick<PageProperty, 'type' | 'value' | 'label' | 'people' | 'files'> }) {
  const v = prop.value
  if (v === null || v === undefined || v === '') return <span className="faint">{tr('Empty')}</span>
  switch (prop.type) {
    case 'select':
      return <span className="prop-chip" data-tone={tone(String(v))}>{String(v)}</span>
    case 'multiselect':
      return <span className="prop-chips">{labelsOf(v).map((l) => <span key={l} className="prop-chip" data-tone={tone(l)}>{l}</span>)}</span>
    case 'number':
      return <span>{typeof v === 'number' ? v.toLocaleString() : String(v)}</span>
    case 'date': {
      return <time dateTime={String(v)}>{formatDateOnly(String(v))}</time>
    }
    case 'user':
      return (
        <span className="prop-people">
          {peopleOf(prop).map(({ id, name }) => name ? (
            <Link key={id} to={`/people/${id}`} className="prop-person">
              <Avatar name={name} id={id} size={18} /> {name}
            </Link>
          ) : (
            <span key={id} className="faint">{tr('Unknown person')}</span>
          ))}
        </span>
      )
    case 'file':
      return (
        <span className="prop-people">
          {prop.files?.map((f) => (
            <a key={f.id} href={`/api/attachments/${f.id}/content`} target="_blank" rel="noopener noreferrer" className="prop-file"><FileIcon file={f} /> {f.filename}</a>
          ))}
        </span>
      )
    case 'url':
      return (
        <a href={String(v)} target="_blank" rel="noopener noreferrer" title={String(v)}>
          {shortUrl(String(v))}
        </a>
      )
    case 'page':
      return prop.label ? (
        <Link to={`/pages/${v}`} className="prop-page">
          <FileText size={13} /> {prop.label}
        </Link>
      ) : (
        <span className="faint">{tr('A page you can\'t open')}</span>
      )
    default:
      return <span className="prop-text">{String(v)}</span>
  }
}

type Draft = { key: string; type: PropertyType; value: PropertyData; label: string | null }

type Saved = Pick<PageProperty, 'key' | 'type' | 'value'>

/** What is being saved, by page. */
const saving = new Map<string, Promise<unknown>>()

/** Changes properties of a page. They are saved all together, so this starts from what they are
 *  now, and one change follows the other: else one would undo another, made in a table or by a
 *  colleague. */
export function changeProperties(id: string, change: (now: Saved[]) => Saved[]) {
  const set = async () => {
    const { properties } = await api.get<{ properties: PageProperty[] }>(`/pages/${id}/properties`)
    return api.put<{ properties: PageProperty[] }>(`/pages/${id}/properties`, { properties: change(properties.map(({ key, type, value }) => ({ key, type, value }))) })
  }
  const done = (saving.get(id) ?? Promise.resolve()).catch(() => {}).then(set)
  saving.set(id, done)
  const forget = () => { if (saving.get(id) === done) saving.delete(id) }
  done.then(forget, forget)
  return done
}

/** Typed key/value fields above the page body; editors add, change and remove them. */
export function PageProperties({ page, canEdit, adding, onAddingDone }: { page: Page; canEdit: boolean; adding: boolean; onAddingDone: () => void }) {
  const qc = useQueryClient()
  const toast = useToast()
  const props = page.properties ?? []
  const [editing, setEditing] = useState<number | 'new' | null>(null)
  useEffect(() => {
    if (adding) {
      setEditing('new')
      onAddingDone()
    }
  }, [adding, onAddingDone])
  const uses = useQuery({
    queryKey: ['space-properties', page.spaceKey],
    queryFn: () => api.get<KeyUse[]>(`/spaces/${page.spaceKey}/properties`),
    enabled: canEdit && editing !== null,
    staleTime: 30_000,
  })
  if (!props.length && editing === null) return null

  /** Puts `next` in the place of the property `old`, or at the end; without it, `old` goes. */
  const save = async (old: string | null, next?: Draft) => {
    const is = (p: Saved, key?: string | null) => p.key.toLowerCase() === key?.toLowerCase()
    const added = next && { key: next.key, type: next.type, value: next.value }
    try {
      const r = await changeProperties(page.id, (now) => {
        if (added && now.some((p) => is(p, old))) return now.map((p) => (is(p, old) ? added : p))
        return [...now.filter((p) => !is(p, old) && !is(p, added?.key)), ...(added ? [added] : [])]
      })
      qc.setQueryData(['page', page.id], (old: Page | undefined) => (old ? { ...old, properties: r.properties } : old))
      qc.invalidateQueries({ queryKey: ['space-properties', page.spaceKey] })
      qc.invalidateQueries({ queryKey: ['report-props'] })
      setEditing(null)
      return true
    } catch (e) {
      toast(e instanceof Error ? e.message : tr('Could not save the property'))
      return false
    }
  }

  return (
    <div className="page-props" role="table" aria-label={tr('Page properties')}>
      {props.map((pr, i) =>
        editing === i ? (
          <PropertyEditor
            key={pr.key}
            page={page.id}
            initial={pr}
            uses={uses.data ?? []}
            taken={props.filter((_, j) => j !== i).map((p) => p.key.toLowerCase())}
            onCancel={() => setEditing(null)}
            onSave={(d) => save(pr.key, d)}
            onRemove={() => save(pr.key)}
          />
        ) : (
          <div className="page-prop" role="row" key={pr.key}>
            <div className="page-prop-key" role="rowheader">
              {canEdit ? (
                <button className="page-prop-key-btn" title={tr('Change this property')} onClick={() => setEditing(i)}>
                  <PropIcon type={pr.type} /> <span>{pr.key}</span>
                </button>
              ) : (
                <span className="page-prop-key-btn">
                  <PropIcon type={pr.type} /> <span>{pr.key}</span>
                </span>
              )}
            </div>
            <div className="page-prop-value" role="cell">
              {canEdit && (pr.value === null || pr.value === '') ? (
                <button className="btn btn-ghost btn-sm faint" onClick={() => setEditing(i)}>{tr('Add a value')}</button>
              ) : (
                <PropertyValue prop={pr} />
              )}
            </div>
          </div>
        ),
      )}
      {editing === 'new' && (
        <PropertyEditor
          page={page.id}
          uses={uses.data ?? []}
          taken={props.map((p) => p.key.toLowerCase())}
          onCancel={() => setEditing(null)}
          onSave={(d) => save(null, d)}
        />
      )}
      {canEdit && editing === null && (
        <div>
          <button className="btn btn-ghost btn-sm" onClick={() => setEditing('new')}>
            <Plus size={13} />{' '}{tr('Add property')}</button>
        </div>
      )}
    </div>
  )
}

function PropIcon({ type }: { type: PropertyType }) {
  const Icon = typeInfo(type).icon
  return <Icon size={13} className="faint" />
}

function PropertyEditor({
  page,
  initial,
  uses,
  taken,
  onSave,
  onCancel,
  onRemove,
}: {
  page: string
  initial?: PageProperty
  uses: KeyUse[]
  taken: string[]
  onSave: (d: Draft) => Promise<boolean>
  onCancel: () => void
  onRemove?: () => void
}) {
  const [key, setKey] = useState(initial?.key ?? '')
  const [type, setType] = useState<PropertyType>(initial?.type ?? 'text')
  const [typeTouched, setTypeTouched] = useState(!!initial)
  const [value, setValue] = useState<PropertyData>(initial?.value ?? null)
  const [label, setLabel] = useState<string | null>(initial?.label ?? null)
  const [busy, setBusy] = useState(false)
  const [uploading, setUploading] = useState(false)
  const keyRef = useRef<HTMLInputElement>(null)
  useEffect(() => keyRef.current?.focus(), [])
  const use = uses.find((u) => u.key.toLowerCase() === key.trim().toLowerCase())
  // a name used elsewhere in the space brings its type along
  useEffect(() => {
    if (use && !typeTouched) setType(use.type)
  }, [use, typeTouched])
  const changeType = (t: PropertyType) => {
    setTypeTouched(true)
    if ([t, type].some((x) => x === 'user' || x === 'page' || x === 'file')) {
      setValue(null)
      setLabel(null)
    } else if (t === 'multiselect') {
      setValue(labelsOf(value))
    } else if (Array.isArray(value)) {
      setValue(value.join(', ') || null)
    } else if (value !== null && t !== 'number' && typeof value === 'number') {
      setValue(String(value))
    }
    setType(t)
  }
  const duplicate = taken.includes(key.trim().toLowerCase())
  const submit = async () => {
    if (!key.trim() || duplicate || busy || uploading) return
    setBusy(true)
    const ok = await onSave({ key: key.trim(), type, value: value === '' ? null : value, label })
    if (!ok) setBusy(false)
  }
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault()
      onCancel()
    } else if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement) && !(e.target instanceof HTMLTextAreaElement && !e.metaKey && !e.ctrlKey)) {
      e.preventDefault()
      submit()
    }
  }
  const listId = useMemo(() => `prop-keys-${Math.random().toString(36).slice(2)}`, [])
  return (
    <div className="page-prop-editor" onKeyDown={onKeyDown}>
      <div className="row" style={{ gap: 6, flexWrap: 'wrap' }}>
        <input
          ref={keyRef}
          className="input"
          style={{ flex: '1 1 160px' }}
          placeholder={tr('Property name')}
          aria-label={tr('Property name')}
          maxLength={100}
          list={listId}
          value={key}
          onChange={(e) => setKey(e.target.value)}
        />
        <datalist id={listId}>
          {uses.filter((u) => !taken.includes(u.key.toLowerCase())).map((u) => <option key={u.key} value={u.key} />)}
        </datalist>
        <select className="select" style={{ width: 150 }} aria-label={tr('Property type')} value={type} disabled={uploading} onChange={(e) => changeType(e.target.value as PropertyType)}>
          {PROPERTY_TYPES.map((t) => <option key={t.type} value={t.type}>{t.label}</option>)}
        </select>
      </div>
      <div style={{ marginTop: 6 }}>
        <ValueInput type={type} value={value} label={label} people={initial?.people} files={initial?.files} page={page} onUploading={(on) => { setUploading(on); setTypeTouched(true) }} suggestions={use?.values ?? []} onChange={(v, l) => { setValue(v); setLabel(l ?? null); if (type === 'file') setTypeTouched(true) }} />
      </div>
      {duplicate && <div className="small" style={{ color: 'var(--danger)', marginTop: 4 }}>{tr('This page already has a property with that name.')}</div>}
      <div className="row" style={{ gap: 6, marginTop: 8 }}>
        <button className="btn btn-primary btn-sm" disabled={!key.trim() || duplicate || busy || uploading} onClick={submit}>{tr('Save')}</button>
        <button className="btn btn-sm" onClick={onCancel}>{tr('Cancel')}</button>
        <span className="spacer" />
        {onRemove && (
          <button className="btn btn-ghost btn-sm" onClick={onRemove}>
            <Trash2 size={13} />{' '}{tr('Remove')}</button>
        )}
      </div>
    </div>
  )
}

/** The input for a value. `onPick` is told about one that is complete with a click, and `colorOf`
 *  gives the labels to pick from the colours they have where the input is. */
export function ValueInput({
  type,
  value,
  label,
  people,
  files,
  page,
  onUploading,
  onUploaded,
  suggestions,
  onChange,
  onPick,
  colorOf,
}: {
  type: PropertyType
  value: PropertyData
  label: string | null
  /** the names of several persons, at first */
  people?: PageProperty['people']
  /** the files there are at first, the page they are attached to, and whether more are on their way */
  files?: PropertyFile[]
  page: string
  onUploading: (busy: boolean) => void
  /** the files, when the input was gone before the upload was done */
  onUploaded?: (v: PropertyData) => void
  suggestions: string[]
  onChange: (v: PropertyData, label?: string | null) => void
  onPick?: (v: PropertyData) => void
  colorOf?: (label: string) => string
}) {
  const listId = useMemo(() => `prop-values-${Math.random().toString(36).slice(2)}`, [])
  const str = value === null ? '' : String(value)
  switch (type) {
    case 'number':
      return <input className="input" type="number" step="any" aria-label={tr('Value')} value={str} onChange={(e) => onChange(e.target.value === '' ? null : e.target.value)} />
    case 'date':
      return <input className="input" type="date" aria-label={tr('Value')} style={{ width: 180 }} value={str} onChange={(e) => onChange(e.target.value || null)} />
    case 'url':
      return <input className="input" type="url" aria-label={tr('Value')} placeholder={tr('https://')} value={str} onChange={(e) => onChange(e.target.value)} />
    case 'select':
      return (
        <>
          <input className="input" aria-label={tr('Value')} placeholder={tr('Pick or type a value')} list={listId} maxLength={200} value={str} onChange={(e) => onChange(e.target.value)} />
          <datalist id={listId}>{suggestions.map((s) => <option key={s} value={s} />)}</datalist>
          {suggestions.length > 0 && (
            <div className="row" style={{ gap: 4, flexWrap: 'wrap', marginTop: 6 }}>
              {suggestions.slice(0, 12).map((s) => (
                <button key={s} type="button" {...look(s, colorOf)} aria-pressed={s === str} onClick={() => (onPick ?? onChange)(s)}>{s}</button>
              ))}
            </div>
          )}
        </>
      )
    case 'multiselect':
      return <LabelsInput value={value} suggestions={suggestions} onChange={onChange} colorOf={colorOf} />
    case 'user':
      return <PeopleInput initial={peopleOf({ value, label, people })} onChange={onChange} />
    case 'file':
      return <FilesInput page={page} initial={(files ?? []).filter((f) => Array.isArray(value) && value.includes(f.id))} onChange={onChange} onUploading={onUploading} onUploaded={onUploaded} />
    case 'page':
      return <PagePicker value={str} label={label} onChange={(v, l) => (v && onPick ? onPick(v) : onChange(v, l))} />
    default:
      return <textarea className="input" rows={2} aria-label={tr('Value')} maxLength={5000} value={str} onChange={(e) => onChange(e.target.value)} />
  }
}

/** The labels of a multi-select: Enter or a comma adds the typed one, a click one used before. */
function LabelsInput({ value, suggestions, onChange, colorOf }: { value: PropertyData; suggestions: string[]; onChange: (labels: string[]) => void; colorOf?: (label: string) => string }) {
  const [labels, setLabels] = useState(() => labelsOf(value))
  const [text, setText] = useState('')
  const input = useRef<HTMLInputElement>(null)
  // what is still being typed is saved as well
  const change = (next: string[], typed: string) => {
    setLabels(next)
    setText(typed)
    onChange(labelsOf([...next, typed]))
  }
  const add = (more: string) => change(labelsOf([...labels, ...labelsOf(more)]), '')
  const has = (l: string) => labels.some((x) => x.toLowerCase() === l.toLowerCase())
  const offered = suggestions.filter((s) => !has(s) && s.toLowerCase().includes(text.trim().toLowerCase())).slice(0, 12)
  return (
    <>
      {/* one box: the labels, then the place to type the next one */}
      <div className="prop-labels" onClick={(e) => e.target === e.currentTarget && input.current?.focus()}>
        {labels.map((l) => (
          <span key={l} {...look(l, colorOf, '')}>
            {l}
            <button type="button" className="prop-chip-x" aria-label={tr('Remove {name}', { name: l })} onClick={() => { change(labels.filter((x) => x !== l), text); input.current?.focus() }}><X size={12} /></button>
          </span>
        ))}
        <input
          ref={input}
          aria-label={tr('Value')}
          placeholder={labels.length ? undefined : tr('Pick or type a value')}
          maxLength={200}
          value={text}
          onChange={(e) => (e.target.value.includes(',') ? add(e.target.value) : change(labels, e.target.value))}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && text.trim()) {
              e.preventDefault()
              e.stopPropagation() // the next Enter saves
              add(text)
            } else if (e.key === 'Backspace' && !text && labels.length) {
              change(labels.slice(0, -1), '')
            }
          }}
        />
      </div>
      {offered.length > 0 && (
        <div className="prop-chips" style={{ marginTop: 6 }}>
          {offered.map((s) => (
            <button key={s} type="button" {...look(s, colorOf)} onClick={() => { add(s); input.current?.focus() }}>{s}</button>
          ))}
        </div>
      )}
    </>
  )
}

/** The people of a person property: a click on somebody found adds them. */
function PeopleInput({ initial, onChange }: { initial: Person[]; onChange: (v: PropertyData, label?: string | null) => void }) {
  const [people, setPeople] = useState(initial)
  const [q, setQ] = useState('')
  const input = useRef<HTMLInputElement>(null)
  const found = useQuery({
    queryKey: ['prop-pick', 'user', q],
    queryFn: () => api.get<{ id: string; name: string }[]>(`/users?q=${encodeURIComponent(q)}`),
    enabled: !!q.trim(),
  })
  const change = (next: Person[]) => {
    setPeople(next)
    setQ('')
    // one person is stored as before there could be several
    onChange(next.length > 1 ? next.map((p) => p.id) : next[0]?.id ?? null, next.length === 1 ? next[0].name : null)
    input.current?.focus()
  }
  const offered = q.trim() ? (found.data ?? []).filter((h) => !people.some((p) => p.id === h.id)).slice(0, 8) : []
  return (
    <div>
      <div className="prop-labels" onClick={(e) => e.target === e.currentTarget && input.current?.focus()}>
        {people.map((p) => {
          const name = p.name ?? tr('Unknown person')
          return (
            <span key={p.id} className="prop-chip prop-person">
              <Avatar name={name} id={p.id} size={16} /> {name}
              <button type="button" className="prop-chip-x" aria-label={tr('Remove {name}', { name })} onClick={() => change(people.filter((x) => x.id !== p.id))}><X size={12} /></button>
            </span>
          )
        })}
        <input
          ref={input}
          aria-label={tr('Search people')}
          placeholder={people.length ? undefined : tr('Search people')}
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && q.trim()) {
              e.stopPropagation() // the next Enter saves
              if (e.nativeEvent.isComposing) return
              e.preventDefault()
              // the first one found
              if (offered[0]) change([...people, offered[0]])
            } else if (e.key === 'Backspace' && !q && people.length) {
              change(people.slice(0, -1))
            }
          }}
        />
      </div>
      {offered.length > 0 && (
        <div className="list-plain" role="listbox" aria-label={tr('People')} style={{ marginTop: 4, maxHeight: 220, overflow: 'auto' }}>
          {offered.map((h) => (
            <button key={h.id} type="button" role="option" aria-selected={false} className="menu-item" style={{ width: '100%' }} onClick={() => change([...people, h])}>
              <Avatar name={h.name} id={h.id} size={18} />
              <span>{h.name}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

/** The files of a file property: uploaded here, or picked from the attachments of the page. */
function FilesInput({ page, initial, onChange, onUploading, onUploaded }: { page: string; initial: PropertyFile[]; onChange: (v: PropertyData) => void; onUploading: (busy: boolean) => void; onUploaded?: (v: PropertyData) => void }) {
  const qc = useQueryClient()
  const toast = useToast()
  const [files, setFiles] = useState(initial)
  const [busy, setBusy] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const shown = useRef(true)
  useEffect(() => {
    shown.current = true
    return () => { shown.current = false }
  }, [])
  const attached = useQuery({ queryKey: ['attachments', page], queryFn: () => api.get<Attachment[]>(`/pages/${page}/attachments`) })
  const idsOf = (list: PropertyFile[]) => (list.length ? list.map((f) => f.id) : null)
  const change = (next: PropertyFile[]) => {
    setFiles(next)
    onChange(idsOf(next))
  }
  /** after a click on a button that goes away */
  const pick = (next: PropertyFile[]) => {
    change(next)
    button.current?.focus()
  }
  const plus = (more: PropertyFile[]) => [...files, ...more.filter((m) => !files.some((f) => f.id === m.id))]
  const upload = async (list: File[]) => {
    if (!list.length || busy) return
    setBusy(true)
    onUploading(true)
    try {
      const form = new FormData()
      list.forEach((f) => form.append('file', f, f.name))
      const next = plus(await api.upload<Attachment[]>(`/pages/${page}/attachments`, form))
      if (shown.current) change(next)
      else onUploaded?.(idsOf(next))
    } catch (e) {
      toast(e instanceof Error ? e.message : tr('Upload failed'))
    } finally {
      // also after an error: some of the files can be there
      qc.invalidateQueries({ queryKey: ['attachments', page] })
      setBusy(false)
      onUploading(false)
    }
  }
  const others = (attached.data ?? []).filter((a) => !files.some((f) => f.id === a.id))
  return (
    <div onDragOver={(e) => { e.preventDefault(); e.stopPropagation() }} onDrop={(e) => { e.preventDefault(); e.stopPropagation(); void upload([...e.dataTransfer.files]) }}>
      {files.map((f) => (
        <div key={f.id} className="row prop-file" style={{ marginBottom: 4 }}>
          <FileIcon file={f} />
          <span style={{ flex: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{f.filename}</span>
          <button type="button" className="icon-btn" title={tr('Remove {name}', { name: f.filename })} aria-label={tr('Remove {name}', { name: f.filename })} disabled={busy} onClick={() => pick(files.filter((x) => x.id !== f.id))}><X size={13} /></button>
        </div>
      ))}
      <input ref={input} type="file" multiple hidden onChange={(e) => { void upload([...e.target.files ?? []]); e.target.value = '' }} />
      <button ref={button} type="button" className="btn btn-sm" aria-disabled={busy} onClick={() => !busy && input.current?.click()}>
        <Upload size={14} aria-hidden="true" /> {busy ? tr('Uploading…') : tr('Upload files (or drop here)')}
      </button>
      {others.length > 0 && (
        <>
          <div className="faint small" style={{ marginTop: 8 }}>{tr('Files attached to this page')}</div>
          <div className="list-plain" role="listbox" aria-label={tr('Files attached to this page')} style={{ maxHeight: 180, overflow: 'auto' }}>
            {others.map((a) => (
              <button key={a.id} type="button" role="option" aria-selected={false} className="menu-item" style={{ width: '100%' }} disabled={busy} onClick={() => pick(plus([a]))}>
                <FileIcon file={a} /> <span style={{ overflowWrap: 'anywhere' }}>{a.filename}</span>
              </button>
            ))}
          </div>
        </>
      )}
    </div>
  )
}

/** Searches pages; shows the pick with a way to clear it. */
function PagePicker({ value, label, onChange }: { value: string; label: string | null; onChange: (v: string | null, label?: string | null) => void }) {
  const [q, setQ] = useState('')
  const hits = useQuery({
    queryKey: ['prop-pick', 'page', q],
    queryFn: () => api.get<SearchHit[]>(`/search?q=${encodeURIComponent(q)}&limit=8`),
    enabled: q.trim().length > 1,
  })
  if (value) {
    return (
      <div className="row" style={{ gap: 6 }}>
        <PropertyValue prop={{ type: 'page', value, label }} />
        <button type="button" className="icon-btn" title={tr('Pick another page')} onClick={() => onChange(null, null)}>
          <X size={13} />
        </button>
      </div>
    )
  }
  return (
    <div>
      <input className="input" aria-label={tr('Search pages')} placeholder={tr('Search pages by title or text')} value={q} onChange={(e) => setQ(e.target.value)} />
      {(hits.data ?? []).length > 0 && (
        <div className="list-plain" role="listbox" style={{ marginTop: 4, maxHeight: 220, overflow: 'auto' }}>
          {hits.data!.slice(0, 8).map((h) => (
            <button key={h.pageId} type="button" role="option" aria-selected={false} className="menu-item" style={{ width: '100%' }} onClick={() => onChange(h.pageId, h.title)}>
              <FileText size={14} />
              <span>{h.title}</span>
              {h.spaceName && <span className="faint small">{h.spaceName}</span>}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
