import { expect, test } from 'claude-code/testing'

import { orb } from './orb'
import { LISTENS, REST } from './pictures'
import { marked, patience, quickest, thinner } from './register'

const picture = (n: number) => ({ type: 'image', source: { type: 'base64', data: 'x'.repeat(n) } })

test('old pictures go first, and the newest message stays whole', () => {
  const said = [1, 2, 3, 4].map(() => ({ role: 'user' as const, content: [picture(100), { type: 'text', text: 'hi' }] }))
  expect(thinner(said, 1000)).toEqual(said)
  const thin = thinner(said, 300)
  expect(thin.map(m => m.content[0]!.type)).toEqual(['text', 'text', 'text', 'image'])
  expect(thin[0]!.content[1]).toEqual({ type: 'text', text: 'hi' })
})

test('only the last words carry the mark for the cache', () => {
  const text = (t: string) => ({ type: 'text', text: t })
  const said = [{ role: 'user' as const, content: [text('a')] }, { role: 'user' as const, content: [text('b'), text('c')] }]
  const out = marked(said)
  expect(out[0]).toEqual(said[0])
  expect(out[1]!.content.map(b => 'cache_control' in b)).toEqual([false, true])
  expect(marked([])).toEqual([])
})

test('the orb is always full of colour, and looks different while it listens', () => {
  for (const what of ['off', 'resting', 'elsewhere', 'broken', 'listening', 'working'] as const) {
    expect(orb(what)).toContain('#DC6F49')
    expect(orb(what).length < 131_072).toBe(true)
  }
  expect(orb('resting')).toContain(REST)
  expect(orb('listening')).toContain(LISTENS)
})

/** The app with a program that runs until `leave` is called. */
function app(on: Parameters<Parameters<typeof test>[2]>[1], where: string, more: Record<string, string> = {}, files: string[] = []) {
  const env: Record<string, string> = { CLAUDE_CODE_ENTRYPOINT: where, OS: 'Windows_NT', ...more }
  const seen = { opened: [] as string[][], sent: [] as string[], toasts: [] as string[], tells: [] as string[], isRead: false, leave: (_code: number) => {}, time: 0 }
  on('env.get', (_, e) => ({ value: env[e.name] }))
  on('fs.exists', (_, e) => ({ value: files.some(f => e.path.replaceAll('\\', '/').endsWith(f)) }))
  on('ui.toast', (_, e) => {
    seen.toasts.push(String(e.text))
    return { value: undefined }
  })
  on('command.register', () => ({ value: { command: 'glider' } }))
  on('agent.register', () => ({ value: { agent: 'glider:helper' } }))
  on('clock.now', () => ({ value: (seen.time += 10_000) }))
  on('process.open', (_, e) => {
    seen.opened.push([...e.argv])
    return { value: { token: `t${seen.opened.length}`, pid: seen.opened.length } }
  })
  on('process.send', (_, e) => {
    seen.sent.push(String(e.text).trim())
    return { value: undefined }
  })
  on('process.read', async () => {
    const text = seen.tells.shift()
    if (text !== undefined) return { value: { stream: 'stdout', text } }
    return { value: { exit: { code: await new Promise<number>(done => ((seen.leave = done), (seen.isRead = true))) } } }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  return seen
}

const START = { cwd: 'C:/work', surface: 'desktop', isInteractive: true } as const
const soon = async (is: () => boolean) => {
  for (let n = 0; n < 200 && !is(); n++) await Promise.resolve()
}

test('its sign is there from the start, and nothing begins before the first press', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'claude-desktop')
  await $.session.start(START)
  await soon(() => seen.opened.length > 0)
  await $.command.run({ command: 'glider', args: '' })
  expect(seen.opened.length).toBe(1)
  expect(seen.opened[0]).toContain('C:/work')
  expect(seen.opened[0]).not.toContain('--show')
  await soon(() => seen.sent.length > 0)
  expect(seen.sent).toEqual(['{"order":"show"}'])
})

test('a PC with an ARM processor gets its own program, if there is one', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'claude-desktop', { PROCESSOR_IDENTIFIER: 'ARMv8 (64-bit) Family 8 Model 1' }, ['/bin/Glider-arm64.exe'])
  await $.session.start(START)
  await soon(() => seen.opened.length > 0)
  expect(seen.opened[0]![0]).toMatch(/Glider-arm64\.exe$/)
})

test('every other PC gets the usual one', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'claude-desktop', { PROCESSOR_IDENTIFIER: 'Intel64 Family 6 Model 154' }, ['/bin/Glider-arm64.exe'])
  await $.session.start(START)
  await soon(() => seen.opened.length > 0)
  expect(seen.opened[0]![0]).toMatch(/\/Glider\.exe$/)
})

test('it is not there outside the desktop app', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'cli')
  await $.session.start(START)
  await soon(() => seen.opened.length > 0)
  expect(seen.opened).toEqual([])
})

test('it is told the permission mode of the app when it starts', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'claude-desktop')
  on('state.get', { plugin: 'engine', key: 'mode' }, () => ({ value: { value: 'bypassPermissions', version: 3 } }) as never)
  await $.session.start(START)
  await soon(() => seen.sent.length > 0)
  expect(seen.sent).toEqual(['{"order":"mode bypassPermissions"}'])
})

test('a press while it is closing brings it back', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'claude-desktop')
  await $.session.start(START)
  const run = (args: string) => $.command.run({ command: 'glider', args })
  await run('')
  await run('off')
  await run('')
  expect(seen.opened.length).toBe(1)
  seen.leave(0)
  await soon(() => seen.opened.length > 1)
  await run('')
  expect(seen.opened.length).toBe(2)
  expect(seen.opened[1]).toContain('--show')
})

test('closed for good, it stays away until it is called', { timeoutMs: 30_000 }, async ($, on) => {
  const seen = app(on, 'claude-desktop')
  seen.tells.push('{"now":"listening"}\n')
  await $.session.start(START)
  await soon(() => seen.isRead)
  seen.leave(9)
  await soon(() => seen.toasts.length > 0)
  expect(seen.toasts).toEqual(['Glider is closed. Type /glider to bring it back.'])
  expect(seen.opened.length).toBe(1)
  await $.command.run({ command: 'glider', args: '' })
  await soon(() => seen.opened.length > 1)
  expect(seen.opened[1]).toContain('--show')
})

/** Claude, that begins to speak after so many turns of the wheel. A number below zero breaks down. */
function claude(...after: number[]) {
  const seen = { asked: 0, stopped: [] as number[] }
  const turns = async (n: number) => {
    for (let i = 0; i < n; i++) await Promise.resolve()
  }
  const stream = (_: unknown, { signal }: { signal: AbortSignal }) => {
    const n = seen.asked++
    signal.addEventListener('abort', () => seen.stopped.push(n))
    const pieces = async function* () {
      await turns(Math.abs(after[n]!))
      if (after[n]! < 0) throw new Error('broken')
      yield { text: `${n}a` }
      yield { text: `${n}b` }
    }
    return Object.assign(pieces(), { result: Promise.resolve({ isAnswered: true, n }) })
  }
  const $ = { model: { stream }, clock: { sleep: () => turns(100) } } as unknown as Parameters<typeof quickest>[0]
  return { $, seen }
}

test('of two answers the quicker one counts, and nothing is heard of the other', async () => {
  const ask = {} as Parameters<typeof quickest>[1]
  const run = async (late: number | undefined, ...after: number[]) => {
    const { $, seen } = claude(...after)
    let heard = ''
    await quickest($, ask, new AbortController().signal, late, t => (heard += t))
    return [heard, seen.asked, seen.stopped]
  }
  expect(await run(0, 500, 20)).toEqual(['1a1b', 2, [0]])
  expect(await run(0, 20, 500)).toEqual(['0a0b', 2, [1]])
  // One that breaks down is not the answer.
  expect(await run(0, -5, 300)).toEqual(['1a1b', 2, [0]])
  // A mere check asks a second time only if the first is late.
  expect(await run(2500, 20)).toEqual(['0a0b', 1, []])
  expect(await run(2500, 900, 20)).toEqual(['1a1b', 2, [0]])
  // While he still speaks nobody waits, so one is enough however long it takes.
  expect(await run(undefined, 900, 20)).toEqual(['0a0b', 1, []])
  const words = (text: string) => ({ role: 'user', content: [{ type: 'text', text }] }) as Parameters<typeof patience>[0]
  expect([words('USER: go'), words('USER...: go'), words('SCREEN: go')].map(patience)).toEqual([0, undefined, 2500])
  let failed = ''
  const both = claude(-5, -9)
  await quickest(both.$, ask, new AbortController().signal, 0, () => {}).catch((e: Error) => (failed = e.message))
  expect(failed).toBe('broken')
})
