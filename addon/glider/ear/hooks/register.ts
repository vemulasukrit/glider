// Glider's ear. Glider starts Claude Code out of sight, with its own dictation on, and this file hands over the words
// as they appear in the message box. Nothing is ever sent as a message, so listening uses nothing of the plan.
import type { EngineInterface, Register } from 'claude-code'

let text = ''
let whole = ''
let wholes = 0
let count = 0
let cleared = 0
/** The engine puts words that were not sent back into the box. They must not stand before the next ones. */
let isOver = false

async function tell($: EngineInterface) {
  const path = await $.env.get('GLIDER_EAR')
  if (path) await $.fs.write(path, JSON.stringify({ n: ++count, text, whole, wholes, cleared }))
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    await tell($)
    return started
  })

  on('prompt.change', async ($, e, next) => {
    if (isOver && e.text !== '') {
      isOver = false
      cleared += 1
      void $.prompt.fill({ text: '' })
      await tell($)
      return next(e)
    }
    text = e.text
    await tell($)
    return next(e)
  })

  on('prompt.submit', async ($, e) => {
    whole = e.text
    wholes += 1
    text = ''
    isOver = true
    await tell($)
    return { drop: 'Glider has it.' }
  }).catch(() => ({ drop: 'Glider only listens here.' }))
}
