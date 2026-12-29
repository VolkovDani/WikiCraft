import { useEffect, useId, useRef } from 'react'
import { createPortal } from 'react-dom'
import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { AppWindow, Maximize2, PanelRight, X } from 'lucide-react'
import { t } from '../i18n'
import { api, type Page } from '../api'
import { IncludedContent, withoutComments } from '../editor/nodes'
import { SymbolTile, parseSymbol } from '../icons'
import { Spinner } from '../ui'
import { PageProperties } from './PageProperties'
import { PreviewResizeHandle } from './ResizeHandle'

const nothing = () => {}

/** Closes the preview that is open: a page can have several reports, but there is room for one. */
let closeOther: (() => void) | null = null

/** A page over the one it was opened from: its text to read, its properties to change. At the side,
 *  the page around stays usable, so the next row can be opened without closing this one. */
export default function PagePreview({ pageId, title, center, onCenter, onClose }: { pageId: string; title: string; center: boolean; onCenter: (center: boolean) => void; onClose: () => void }) {
  const q = useQuery({ queryKey: ['page', pageId], queryFn: () => api.get<Page>(`/pages/${pageId}`), retry: false })
  const box = useRef<HTMLElement>(null)
  const id = useId()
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
  const move = center ? t('Show beside the page') : t('Show in the centre')
  // the same element at both places: what is being typed stays
  return createPortal(
    <>
    {center && <div className="page-preview-back" onMouseDown={(e) => { e.preventDefault(); onClose() }} />}
    <aside ref={box} id={id} className="page-preview" data-center={center || undefined} role={center ? 'dialog' : undefined} aria-modal={center || undefined} tabIndex={-1} aria-label={t('Preview of “{title}”', { title: page?.title ?? title })} onMouseDown={(e) => e.stopPropagation()}>
      {!center && <PreviewResizeHandle controls={id} />}
      <header>
        <Link className="btn btn-ghost btn-sm" to={`/pages/${pageId}`} onClick={(e) => e.stopPropagation() /* the editor would follow it in this tab */}><Maximize2 size={14} aria-hidden="true" /> {t('Open page')}</Link>
        <span className="spacer" />
        <button className="icon-btn" title={move} aria-label={move} onClick={() => onCenter(!center)}>{center ? <PanelRight size={16} /> : <AppWindow size={16} />}</button>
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
    </aside>
    </>,
    document.body,
  )
}
