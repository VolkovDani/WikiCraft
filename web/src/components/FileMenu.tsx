import { t as tr } from '../i18n'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { CircleMinus, ExternalLink, MoreVertical, Pencil, Trash2 } from 'lucide-react'
import { api } from '../api'
import { useToast } from '../ui'

interface NamedFile {
  id: string
  filename: string
}

/** Shows a page's files as they are now: in its attachments, its properties and in reports. */
export const refreshFiles = (qc: QueryClient, page: string) => Promise.all([['attachments', page], ['page', page], ['report-props']].map((queryKey) => qc.invalidateQueries({ queryKey })))

/** Where a file is; with its name, as browsers keep an address with the name it had for a while. */
export const fileUrl = (file: NamedFile) => `/api/attachments/${file.id}/content?name=${encodeURIComponent(file.filename)}`

/** Asks for a new name; false: it stays. The ending isn't changed, as it says what the file is. */
export async function renameFile(file: NamedFile) {
  // not the end of `report 12.05`
  const ending = file.filename.match(/[^.](\.(?=\d*[a-z])[a-z0-9]{1,10})$/i)?.[1] ?? ''
  const old = file.filename.slice(0, file.filename.length - ending.length)
  const typed = window.prompt(ending ? tr('New name of the file (it still ends in {ending})', { ending }) : tr('New name of the file'), old)
  let name = typed?.replace(/[/\\]/g, '-').trim() ?? ''
  if (ending && name.toLowerCase().endsWith(ending.toLowerCase())) name = name.slice(0, -ending.length).trim()
  if (!name || name === old) return false
  await api.patch(`/attachments/${file.id}`, { filename: name + ending })
  return true
}

/** The ⋮ beside a file in a property. The menu is outside the table, which would cut it off where
 *  it scrolls. */
export function FileMenu({ file, page, mayRename = true, mayDelete = true, onRemove }: { file: NamedFile; page: string; mayRename?: boolean; mayDelete?: boolean; onRemove: () => Promise<unknown> }) {
  const qc = useQueryClient()
  const toast = useToast()
  const button = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLDivElement>(null)
  const [place, setPlace] = useState<DOMRect | null>(null)
  const open = !!place
  useEffect(() => {
    if (!open) return
    menu.current?.querySelector<HTMLElement>('a, button')?.focus({ preventScroll: true })
    const close = () => setPlace(null)
    const move = () => { if (button.current?.isConnected) setPlace(button.current.getBoundingClientRect()) }
    const away = (e: PointerEvent) => { if (!menu.current?.contains(e.target as Node) && !button.current?.contains(e.target as Node)) close() }
    // on the document: before a page preview, which would close as well
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation()
        close()
        button.current?.focus()
        return
      }
      const step = e.key === 'ArrowDown' || (e.key === 'Tab' && !e.shiftKey) ? 1 : e.key === 'ArrowUp' || e.key === 'Tab' ? -1 : 0
      if (!step) return
      // round and round: the menu is at the end of the document, not beside its button
      e.preventDefault()
      e.stopPropagation()
      const items = [...menu.current?.querySelectorAll<HTMLElement>('a, button') ?? []]
      const at = items.indexOf(document.activeElement as HTMLElement)
      items.at((Math.max(at, step < 0 ? 0 : -1) + step) % items.length)?.focus()
    }
    document.addEventListener('pointerdown', away, true)
    document.addEventListener('keydown', key, true)
    window.addEventListener('scroll', move, true)
    window.addEventListener('resize', move)
    return () => {
      document.removeEventListener('pointerdown', away, true)
      document.removeEventListener('keydown', key, true)
      window.removeEventListener('scroll', move, true)
      window.removeEventListener('resize', move)
    }
  }, [open])
  const run = async (work: () => Promise<unknown>) => {
    setPlace(null)
    button.current?.focus()
    try {
      if ((await work()) !== false) await refreshFiles(qc, page)
    } catch (e) {
      toast(e instanceof Error ? e.message : tr('error'))
    }
  }
  const erase = async () => {
    if (!confirm(tr('Delete {filename}?', { filename: file.filename }))) return false
    await api.del(`/attachments/${file.id}`)
  }
  const name = tr('More for {filename}', { filename: file.filename })
  const rtl = document.documentElement.dir === 'rtl'
  return (
    <>
      <button ref={button} type="button" className="file-menu-btn" title={name} aria-label={name} aria-expanded={open} onClick={(e) => { e.stopPropagation(); setPlace(open ? null : e.currentTarget.getBoundingClientRect()) }}><MoreVertical size={14} aria-hidden="true" /></button>
      {place && createPortal(
        <div
          ref={menu}
          className="menu file-menu"
          role="group"
          aria-label={name}
          style={{
            left: Math.max(8, Math.min(rtl ? place.right - 240 : place.left, window.innerWidth - 248)),
            ...(place.bottom > window.innerHeight - 190 ? { bottom: window.innerHeight - place.top + 4 } : { top: place.bottom + 4 }),
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="file-menu-name" title={file.filename}>{file.filename}</div>
          <a className="menu-item" href={fileUrl(file)} target="_blank" rel="noopener noreferrer" onClick={() => setPlace(null)}><ExternalLink size={15} aria-hidden="true" /> {tr('Open')}</a>
          {mayRename && <button className="menu-item" onClick={() => void run(() => renameFile(file))}><Pencil size={15} aria-hidden="true" /> {tr('Rename…')}</button>}
          <button className="menu-item" title={tr('It stays attached to the page')} onClick={() => void run(onRemove)}><CircleMinus size={15} aria-hidden="true" /> {tr('Remove from this property')}</button>
          {mayDelete && (
            <>
              <div className="menu-sep" />
              <button className="menu-item" onClick={() => void run(erase)}><Trash2 size={15} aria-hidden="true" /> {tr('Delete the file…')}</button>
            </>
          )}
        </div>,
        document.body,
      )}
    </>
  )
}
