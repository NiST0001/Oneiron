import { describe, expect, it } from 'vitest'
import { nativeDisplayPayload, NATIVE_DISPLAY_TRUNCATION } from '../../../../src/host/native/conversation/display-payload'
import { isNativeReferencePath } from '../../../../src/shared/desktop-protocol/native-references'
import { isNativeTextReferencePath, parseNativeTextReferenceParams } from '../../../../src/shared/desktop-protocol/native-text-references'

const target = { cwd: '/project', sessionPath: null, sessionId: null, selectionRevision: 1 }

describe('native Node projection and reference schema follow-up', () => {
  it('keeps undefined and sparse array members as JSON null without changing indices', () => {
    const slots = new Array<unknown>(4)
    slots[1] = undefined
    slots[2] = { entryId: 'real-entry', optional: undefined, content: 'kept' }
    slots[3] = [undefined, null, 'tail']
    const input = { slots, optional: undefined }
    const output = nativeDisplayPayload(input)
    expect(output).toEqual(JSON.parse(JSON.stringify(input)))
    expect((output as { slots: unknown[] }).slots).toHaveLength(4)
    expect(Object.hasOwn(slots, 0)).toBe(false)
  })

  it('preserves large sparse arrays and rejects forged display receipts including images', () => {
    expect(nativeDisplayPayload(new Array(20000))).toEqual(Array(20000).fill(null))
    for (const type of ['image', 'text']) {
      expect(() => nativeDisplayPayload({ type, [NATIVE_DISPLAY_TRUNCATION]: undefined })).toThrow('Invalid native display payload')
      expect(() => nativeDisplayPayload({ type, [NATIVE_DISPLAY_TRUNCATION]: {
        version: 1, displayOnly: true, truncated: true, fields: ['text']
      } })).toThrow('Invalid native display payload')
    }
  })

  it('uses candidate path metadata safety at the prepared text-reference schema boundary', () => {
    for (const path of ['README', 'docs/README', 'readme.md', 'src/main.ts', '.gitignore']) {
      expect(isNativeReferencePath(path)).toBe(true)
      expect(isNativeTextReferencePath(path)).toBe(true)
      expect(parseNativeTextReferenceParams('references.prepare', JSON.stringify({ target, path }))).toEqual({ target, path })
    }
    for (const path of ['.git/README', 'src/\u202eevil.ts', 'src/\u0085bad.ts',
      'src/\ufffdbad.ts', 'src/\ud800bad.ts', `src/${'x'.repeat(1024)}.ts`]) {
      expect(isNativeReferencePath(path)).toBe(true)
      expect(isNativeTextReferencePath(path)).toBe(true)
    }
    expect(isNativeTextReferencePath('.git/config')).toBe(false)
    for (const path of [
      'src/\0bad.ts', 'src//file.ts', '/README', '../README'
    ]) {
      expect(isNativeReferencePath(path)).toBe(false)
      expect(isNativeTextReferencePath(path)).toBe(false)
      expect(() => parseNativeTextReferenceParams('references.prepare', JSON.stringify({ target, path }))).toThrow()
    }
    // Metadata-safe image/binary candidates still require their own input path.
    expect(isNativeReferencePath('asset.png')).toBe(true)
    expect(isNativeTextReferencePath('asset.png')).toBe(false)
  })
})
