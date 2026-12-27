import type { Now } from '../types'
import { LISTENS, REST } from './pictures'

const PETALS =
  'M3.78 10.85A5.0 5.0 0 1 1 10.85 3.78A1.7 1.7 0 0 0 13.15 3.78A5.0 5.0 0 1 1 20.22 10.85A1.7 1.7 0 0 0 20.22 13.15A5.0 5.0 0 1 1 13.15 20.22A1.7 1.7 0 0 0 10.85 20.22A5.0 5.0 0 1 1 3.78 13.15A1.7 1.7 0 0 0 3.78 10.85Z'
const ARROW = 'M8.2 8.9c-.35-.9.5-1.75 1.4-1.4l7 2.7c1 .4.95 1.8-.1 2.1l-2.7.8-.95 2.75c-.35 1-1.750 1.050-2.150.050z'

/**
 * Always full of Claude's clay. Closed petals rest; open ones with light around them mean that the microphone is on.
 * The drawn petals below are only seen where a surface takes pictures out of a drawing.
 */
export function orb(now: Now): string {
  const isOn = now === 'listening' || now === 'working'
  const beat =
    now === 'working' || now === 'starting'
      ? '<animate attributeName="opacity" values="1;.62;1" dur="1s" repeatCount="indefinite"/>'
      : now === 'listening'
        ? '<animateTransform attributeName="transform" type="translate" values="0 0;-.72 -.72;0 0" dur="2.4s" repeatCount="indefinite" additive="sum"/><animateTransform attributeName="transform" type="scale" values="1;1.06;1" dur="2.4s" repeatCount="indefinite" additive="sum"/>'
        : ''
  return `<svg xmlns="http://www.w3.org/2000/svg" width="26" height="26" viewBox="0 0 24 24"><defs><linearGradient id="g" x1=".4" y1="0" x2=".58" y2="1"><stop offset="0" stop-color="#FFA883"/><stop offset=".48" stop-color="#DC6F49"/><stop offset="1" stop-color="#AE3F1A"/></linearGradient></defs><g>${beat}<g transform="translate(2.4 2.4) scale(.8)"><path d="${PETALS}" fill="url(#g)"/><path d="${ARROW}" fill="#5A1C0C"/></g><image href="${isOn ? LISTENS : REST}" width="24" height="24"/></g></svg>`
}
