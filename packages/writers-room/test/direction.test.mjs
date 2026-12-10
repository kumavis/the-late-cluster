// The owner's direction (docs/WORKFLOW.md, "The owner's direction"): production/owner-direction.md
// reaches the briefs of researchers, reviewers and writers, and no other role's; with no file, no
// brief changes.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { renderBrief, ownerDirection } from '../src/briefs.mjs'
import { task } from '../src/stage/common.mjs'
import { cleanup, ctxFor, fakeRepo, makeEpisode } from './helpers.mjs'

const WORDS = 'Celebrate what the community made; weave a theme through it.'

test("owner's direction: in the briefs of researchers, reviewers and writers only", async () => {
  const root = fakeRepo()
  try {
    makeEpisode(root, { files: { 'production/owner-direction.md': `# The owner's direction\n\n${WORDS}\n` } })
    const ctx = await ctxFor(root)
    assert.equal(ownerDirection(ctx), `# The owner's direction\n\n${WORDS}`)
    for (const role of ['researcher', 'reviewer', 'writer']) {
      const { text } = renderBrief(ctx, task(ctx, 'brainstorm', { id: `t.${role}`, role, title: 'T', writes: ['x.json'], instructions: ['go'] }))
      assert.match(text, /## The owner's direction for this episode/, role)
      assert.ok(text.includes(WORDS), role)
      assert.ok(!text.includes("# The owner's direction\n"), `${role}: the file's own heading is dropped`)
      assert.ok(text.indexOf('## The task') < text.indexOf("## The owner's direction"), `${role}: after the task`)
    }
    for (const role of ['builder', 'sound-editor', 'auditor']) {
      const { text } = renderBrief(ctx, task(ctx, 'stage', { id: `t.${role}`, role, title: 'T', writes: ['x.json'], instructions: ['go'] }))
      assert.ok(!text.includes(WORDS), role)
    }
  } finally {
    cleanup(root)
  }
})

test("owner's direction: no file, or an empty one, changes no brief", async () => {
  const root = fakeRepo()
  try {
    makeEpisode(root, { files: { 'production/owner-direction.md': '  \n' } })
    const ctx = await ctxFor(root)
    assert.equal(ownerDirection(ctx), null)
    const { text } = renderBrief(ctx, task(ctx, 'brainstorm', { id: 't.w', role: 'writer', title: 'T', writes: ['x.json'], instructions: ['go'] }))
    assert.ok(!text.includes("owner's direction"))
  } finally {
    cleanup(root)
  }
})
