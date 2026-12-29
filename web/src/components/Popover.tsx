import { useEffect, useRef } from 'react'

/** A button with a panel below it; a click elsewhere or Escape closes it. */
export function Popover({ open, onOpen, icon, title, look = 'icon-btn', start, children }: { open: boolean; onOpen: (open: boolean) => void; icon: React.ReactNode; title: string; look?: string; start?: boolean; children: React.ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  const close = useRef(onOpen)
  close.current = onOpen
  useEffect(() => {
    if (!open) return
    const away = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) close.current(false) }
    // on the document: the focus is lost when the button that had it goes away
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      close.current(false)
      box.current?.querySelector('button')?.focus()
    }
    document.addEventListener('pointerdown', away, true)
    document.addEventListener('keydown', key, true)
    return () => {
      document.removeEventListener('pointerdown', away, true)
      document.removeEventListener('keydown', key, true)
    }
  }, [open])
  return (
    <div className="view-pop" ref={box}>
      <button className={look} title={title} aria-expanded={open} onClick={() => onOpen(!open)}>{icon}</button>
      {open && <div className="dropdown menu view-menu" data-start={start || undefined} role="group" aria-label={title}>{children}</div>}
    </div>
  )
}
