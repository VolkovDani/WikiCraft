import { useEffect, useLayoutEffect, useReducer, useRef, useState } from 'react'
import { t } from '../i18n'

interface Resizable {
  /** where the chosen width is kept, in this browser */
  storageKey: string
  /** the CSS variable that gets the chosen width, on the parent element; not set for the default */
  variable: string
  label: string
  controls: string
  className?: string
  min: number
  max: () => number
  standard: () => number
  /** the handle is at the start of what it resizes, not at its end */
  atStart?: boolean
}

export function SidebarResizeHandle() {
  return <ResizeHandle storageKey="wc-sidebar-width" variable="--navigation-width" label={t('Navigation sidebar width')} controls="navigation-sidebar" min={200} max={() => 480} standard={() => 280} />
}

/** For the preview of a page at the side. The numbers are also in the CSS of `.page-preview`. */
export function PreviewResizeHandle({ controls }: { controls: string }) {
  return (
    <ResizeHandle
      storageKey="wc-preview-width"
      variable="--preview-width"
      label={t('Preview width')}
      controls={controls}
      className="page-preview-resize"
      min={360}
      max={() => Math.round(window.innerWidth * 0.92)}
      standard={() => Math.round(Math.min(680, window.innerWidth * 0.48))}
      atStart
    />
  )
}

function saved(storageKey: string) {
  try {
    const width = Number(localStorage.getItem(storageKey))
    if (width > 0 && Number.isFinite(width)) return width
  } catch {
    // Resizing still works when browser storage is unavailable.
  }
  return null
}

/** Changes the width of the element beside it: by dragging, or with the arrow keys. */
function ResizeHandle({ storageKey, variable, label, controls, className, min, max, standard, atStart }: Resizable) {
  const clamp = (width: number) => Math.max(min, Math.min(max(), Math.round(width)))
  // null: the default width, which can depend on the window
  const [chosen, setWidth] = useState(() => saved(storageKey))
  const width = clamp(chosen ?? standard())
  // the limits and the default can depend on the size of the window
  const [, resized] = useReducer((n: number) => n + 1, 0)
  useEffect(() => {
    window.addEventListener('resize', resized)
    return () => window.removeEventListener('resize', resized)
  }, [])
  const [dragging, setDragging] = useState(false)
  const handle = useRef<HTMLDivElement>(null)
  const drag = useRef<{ x: number; width: number; direction: number } | null>(null)

  useLayoutEffect(() => {
    // Update the layout without re-rendering what is resized on every pointer move.
    const style = handle.current?.parentElement?.style
    if (chosen === null) style?.removeProperty(variable)
    else style?.setProperty(variable, `${width}px`)
  }, [chosen, width, variable])

  // on its own: a resized window must not write over a width chosen in another tab
  useEffect(() => {
    if (dragging) return
    try {
      if (chosen === null) localStorage.removeItem(storageKey)
      else localStorage.setItem(storageKey, String(chosen))
    } catch {
      // Without storage the width lasts as long as this handle is shown.
    }
  }, [chosen, dragging, storageKey])

  return (
    <div
      ref={handle}
      className={`${className ?? 'sidebar-resize'}${dragging ? ' dragging' : ''}`}
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-controls={controls}
      aria-orientation="vertical"
      aria-valuemin={min}
      aria-valuemax={max()}
      aria-valuenow={width}
      onPointerDown={(event) => {
        if (!event.isPrimary || event.button !== 0) return
        event.preventDefault()
        const target = event.currentTarget
        target.blur()
        target.setPointerCapture(event.pointerId)
        drag.current = { x: event.clientX, width, direction: (getComputedStyle(target).direction === 'rtl') !== !!atStart ? -1 : 1 }
        setDragging(true)
      }}
      onPointerMove={(event) => {
        const start = drag.current
        if (start && event.currentTarget.hasPointerCapture(event.pointerId)) {
          setWidth(clamp(start.width + start.direction * (event.clientX - start.x)))
        }
      }}
      onLostPointerCapture={() => {
        drag.current = null
        setDragging(false)
      }}
      onDoubleClick={() => setWidth(null)}
      onKeyDown={(event) => {
        switch (event.key) {
          case 'ArrowLeft':
          case 'ArrowRight': {
            const rtl = getComputedStyle(event.currentTarget).direction === 'rtl'
            const increase = (event.key === 'ArrowRight') !== (rtl !== !!atStart)
            setWidth((current) => clamp(clamp(current ?? standard()) + (increase ? 16 : -16)))
            break
          }
          case 'Home': setWidth(min); break
          case 'End': setWidth(clamp(max())); break
          default: return
        }
        event.preventDefault()
      }}
    />
  )
}
