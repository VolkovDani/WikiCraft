import { t as tr } from './i18n'

/** The colours of labels: values of select and multi-select properties, and the columns of a board. */
export const LABEL_COLORS = ['gray', 'brown', 'orange', 'yellow', 'green', 'blue', 'purple', 'pink', 'red']

export const COLOR_NAMES: Record<string, string> = { gray: tr('Grey'), brown: tr('Brown'), orange: tr('Orange'), yellow: tr('Yellow'), green: tr('Green'), blue: tr('Blue'), purple: tr('Purple'), pink: tr('Pink'), red: tr('Red') }

/** Common states and the colour people expect, in the languages of the interface. */
const STATE_COLORS: [string, RegExp][] = [
  ['green', /^(done|completed?|closed|approved|finished|resolved|low|erledigt|fertig|abgeschlossen|geschlossen|genehmigt|gelöst|niedrig|terminée?|finie?|fermée?|approuvée?|résolue?|faible|bas(se)?)$/],
  ['blue', /^(in progress|doing|active|started|in review|in arbeit|in bearbeitung|aktiv|begonnen|in prüfung|en cours|actif|commencée?|en révision)$/],
  ['gray', /^(to[ -]?do|open|not started|backlog|new|planned|zu erledigen|offen|nicht begonnen|neu|geplant|à faire|ouverte?|non commencée?|nouveau|nouvelle|prévue?|planifiée?)$/],
  ['yellow', /^(medium|waiting|on hold|paused|mittel|wartet|wartend|pausiert|moyen(ne)?|en attente|en pause)$/],
  ['red', /^(blocked|overdue|failed|rejected|critical|high|blockiert|überfällig|fehlgeschlagen|abgelehnt|kritisch|hoch|bloquée?|en retard|échouée?|rejetée?|refusée?|critique|haute?|élevée?)$/],
]

/** Same value, same colour; common states get the colour people expect. */
export function autoColor(v: string) {
  const s = v.toLowerCase().replace(/[^\p{L}\p{N} -]/gu, '').trim()
  const state = STATE_COLORS.find(([, words]) => words.test(s))
  if (state) return state[0]
  let h = 0
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return LABEL_COLORS[1 + (h % (LABEL_COLORS.length - 1))]
}

/** The colour chosen for a value, in any case. */
export const chosenColor = (colors: Record<string, string> | undefined, value: string) =>
  colors && (colors[value] ?? Object.entries(colors).find(([v]) => v.toLowerCase() === value.toLowerCase())?.[1])
