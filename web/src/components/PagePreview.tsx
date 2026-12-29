import { useEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { Maximize2, X } from 'lucide-react'
import { t } from '../i18n'
import { api, type Page } from '../api'
import { IncludedContent, withoutComments } from '../editor/nodes'
import { SymbolTile, parseSymbol } from '../icons'
import { Spinner } from '../ui'
import { PageProperties } from './PageProperties'

const nothing = () => {}

/** Closes the preview that is open: a page can have several reports, but there is room for one. */
let closeOther: (() => void) | null = null

/** A page beside the one it was opened from: its text to read, its properties to change. The page
 *  around stays usable, so the next row can be opened without closing this one. */
export default function PagePreview({ pageId, title, onClose }: { pageId: string; title: string; onClose: () => void }) {
  const q = useQuery({ queryKey: ['page', pageId], queryFn: () => api.get<Page>(`/pages/${pageId}`), retry: false })
  const box = useRef<HTMLElement>(null)
  const page = q.data
  const close = useRef(onClose)
  close.current = onClose
  useEffect(() => {
    const mine = () => close.current()
    closeOther?.()
    closeOther = mine
    return () => { if (closeOther === mine) closeOther = null }
  }, [])
  useEffect(() => box.current?.focus({ preventScroll: true }), [pageId])
  useEffect(() => {
    // whatever else is open (a dialog, the search, a cell's input) takes the key first; it can be
    // closed by the time the key gets here, so look before
    let ours = false
    const before = (e: KeyboardEvent) => {
      const active = document.activeElement
      const elsewhere = active?.matches('input, textarea, select') && !box.current?.contains(active)
      ours = e.key === 'Escape' && !elsewhere && !document.querySelector('.modal-backdrop, .lightbox')
    }
    const key = (e: KeyboardEvent) => { if (ours && !e.defaultPrevented) close.current() }
    window.addEventListener('keydown', before, true)
    document.addEventListener('keydown', key)
    return () => {
      window.removeEventListener('keydown', before, true)
      document.removeEventListener('keydown', key)
    }
  }, [])
  return createPortal(
    <aside ref={box} className="page-preview" tabIndex={-1} aria-label={t('Preview of “{title}”', { title: page?.title ?? title })} onMouseDown={(e) => e.stopPropagation()}>
      <header>
        <Link className="btn btn-ghost btn-sm" to={`/pages/${pageId}`}><Maximize2 size={14} aria-hidden="true" /> {t('Open page')}</Link>
        <button className="icon-btn" title={t('Close')} aria-label={t('Close')} onClick={onClose}><X size={16} /></button>
      </header>
      <div className="page-preview-body" key={pageId}>
        <h2>{parseSymbol(page?.icon) && <SymbolTile value={page!.icon!} size={30} />}{page?.title ?? title}</h2>
        {q.isLoading ? <Spinner /> : !page ? <div className="faint">{t('Page not available.')}</div> : (
          <>
            <PageProperties page={page} canEdit={!!page.access.edit} adding={false} onAddingDone={nothing} />
            <IncludedContent pageId={page.id} doc={withoutComments(page.content)} chain={[page.id]} />
          </>
        )}
      </div>
    </aside>,
    document.body,
  )
}
