// Example Headlamp extension using the TypeScript SDK. Run by Headlamp as
// `node index.ts` (Node 22.18+ strips the types; no build step).
import { run, type Context, type SdkListItem } from './lib/headlamp.ts'

const GREETINGS = [
  { id: 'en', text: 'Hello', language: 'English', region: 'Europe' },
  { id: 'nl', text: 'Hallo', language: 'Dutch', region: 'Europe' },
  { id: 'fr', text: 'Bonjour', language: 'French', region: 'Europe' },
  { id: 'es', text: 'Hola', language: 'Spanish', region: 'Europe' },
  { id: 'ja', text: 'こんにちは', language: 'Japanese', region: 'Asia' },
  { id: 'hi', text: 'नमस्ते', language: 'Hindi', region: 'Asia' },
  { id: 'sw', text: 'Habari', language: 'Swahili', region: 'Africa' },
]

async function copyGreeting(ctx: Context, text: string) {
  await ctx.copy(text)
  const count = ((await ctx.storage.get<number>('copies')) ?? 0) + 1
  await ctx.storage.set('copies', count)
  ctx.toast(`Copied “${text}”`, { style: 'success', message: `${count} greetings copied so far` })
}

function items(ctx: Context): SdkListItem[] {
  return GREETINGS.map((g) => ({
    id: g.id,
    title: g.text,
    subtitle: g.language,
    section: g.region,
    keywords: [g.language],
    accessories: [{ tag: g.id.toUpperCase() }],
    actions: [
      { id: 'copy', title: 'Copy Greeting', onAction: () => copyGreeting(ctx, g.text) },
      {
        id: 'details',
        title: 'Show Details',
        shortcut: { key: 'd', modifiers: ['cmd'] },
        onAction: () =>
          ctx.push({
            type: 'detail',
            title: g.language,
            markdown: `# ${g.text}\n\n**${g.text}** is how you say hello in *${g.language}*.\n\n- Region: ${g.region}\n- Code: \`${g.id}\``,
            metadata: [
              { label: 'Language', value: g.language },
              { label: 'Region', value: g.region },
            ],
            actions: [{ id: 'copy', title: 'Copy Greeting', onAction: () => copyGreeting(ctx, g.text) }],
          }),
      },
      {
        id: 'greet',
        title: 'Greet Someone…',
        shortcut: { key: 'g', modifiers: ['cmd'] },
        onAction: () =>
          ctx.push({
            type: 'form',
            title: `Greet in ${g.language}`,
            fields: [
              { id: 'who', type: 'text', title: 'Name', value: String(ctx.preferences.name ?? ''), required: true },
              { id: 'excited', type: 'checkbox', title: 'Excited', value: true },
            ],
            actions: [
              {
                id: 'submit',
                title: 'Copy Greeting',
                onAction: async ({ formValues }) => {
                  const who = String(formValues?.who ?? '').trim()
                  if (!who) {
                    ctx.toast('Enter a name', { style: 'failure' })
                    return
                  }
                  await copyGreeting(ctx, `${g.text}, ${who}${formValues?.excited ? '!' : '.'}`)
                  ctx.pop()
                },
              },
            ],
          }),
      },
    ],
  }))
}

run({
  commands: {
    greetings(ctx) {
      ctx.render({ type: 'list', searchBarPlaceholder: 'Search greetings…', items: items(ctx) })
    },
    async 'random-greeting'(ctx) {
      const g = GREETINGS[Math.floor(Math.random() * GREETINGS.length)]
      await copyGreeting(ctx, g.text)
      ctx.closePanel()
    },
  },
})
