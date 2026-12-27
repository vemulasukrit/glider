/** What Glider is doing. `elsewhere`: the one on the screen belongs to another open session. */
export type Now = 'off' | 'starting' | 'resting' | 'waiting' | 'listening' | 'working' | 'elsewhere' | 'broken'

declare module 'claude-code' {
  interface PluginState {
    glider: { now: Now }
  }
}
