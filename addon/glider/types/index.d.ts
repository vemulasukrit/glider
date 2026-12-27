/** What Glider is doing. `elsewhere`: the one on the screen belongs to another open session. `closed`: the user has closed it for good. */
export type Now = 'off' | 'starting' | 'resting' | 'waiting' | 'listening' | 'working' | 'elsewhere' | 'broken' | 'closed'

declare module 'claude-code' {
  interface PluginState {
    glider: { now: Now }
  }
}
