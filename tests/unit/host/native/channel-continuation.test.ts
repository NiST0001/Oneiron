import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'

it.each(['direct', 'group'] as const)('keeps %s continuation across silent turns outside the history window', async kind => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-channel-continuation-'))
  const journal = new ChannelJournal(root)
  try {
    const account = JSON.stringify(['bot', 'qq', 'app'])
    const message = { kind, conversation: 'room', sender: 'user', id: 'next', text: '继续' }
    const receive = (id: string, sender = message.sender) => journal.receive(account, { ...message, id, text: id, sender })!
    const history = (before: number) => journal.history(account, message, 1, 'bot', 'Bot', before)
    journal.mark(receive('first'), 'more', '', 'head', 'tail')
    journal.mark(receive('silent'), 'ignored')
    journal.mark(receive('other', 'other-user'), 'more', '', 'other head', 'other tail')
    const next = journal.receive(account, message)!
    journal.mark(next, 'sent', '', 'tail')
    journal.mark(receive('silent again'), 'ignored')
    const previous = history(next)
    expect(previous.messages.map(m => m.text)).toEqual(['silent'])
    expect(previous.rest).toBe('tail')
    expect(history(receive('after')).rest).toBe('')
    const lines = [{ text: '[[NEXT]]\n~~~', pause: 0 }, { text: '正文', pause: 1500 }]
    journal.mark(receive('code'), 'more', '', '~~~js\n', lines)
    journal.mark(receive('quiet'), 'ignored')
    expect(history(receive('resume')).rest).toEqual(lines)
  } finally {
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
})
