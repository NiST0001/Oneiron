import type { ChannelMedia, IncomingText, MarketFace } from '../adapter'
import { GroupJournal } from './groups'

export const pictureSchema = `CREATE TABLE IF NOT EXISTS channel_picture (
  id INTEGER PRIMARY KEY AUTOINCREMENT, seq INTEGER REFERENCES delivery(seq) ON DELETE CASCADE,
  source TEXT, origin TEXT, ordinal INTEGER, position INTEGER, author TEXT, handle TEXT, mime TEXT, face TEXT, favorite BLOB,
  UNIQUE(seq,source,position))`

export interface PictureScope { account: string; message: IncomingText; blocked: string[] }

export abstract class ImageJournal extends GroupJournal {
  indexPictures(seq: number, source: string, media: ChannelMedia[]) {
    let position = 0, quoted = 0
    for (const item of media) {
      if (!item.mime.startsWith('image/')) continue
      this.statement(`INSERT OR IGNORE INTO channel_picture(seq,source,position,origin,ordinal,author,handle,mime,face)
        VALUES(?,?,?,?,?,?,?,?,?)`).run(seq, source, position, item.origin ?? source, item.origin ? quoted++ : position,
        item.author ?? '', item.fileId ?? null, item.mime,
        item.face ? JSON.stringify(item.face) : null)
      position++
    }
  }

  pictures({ account, message, blocked }: PictureScope, id?: number, favorites = false, before?: number) {
    const rows = this.statement(`SELECT p.id,p.source,p.position,p.origin,p.ordinal,p.author,p.handle,p.mime,p.face,
      p.favorite IS NOT NULL AS saved,CASE WHEN ? THEN p.favorite END AS bytes,d.time,d.sender,d.name
      FROM delivery d JOIN channel_picture p ON d.seq=p.seq
      WHERE d.account=? AND d.kind=? AND d.room=? AND d.state<>'blocked'
        AND d.sender NOT IN (SELECT value FROM json_each(?)) AND p.author NOT IN (SELECT value FROM json_each(?))
        AND (? IS NULL OR p.id=?) AND (?=0 OR p.favorite IS NOT NULL) AND p.id<? ORDER BY p.id DESC LIMIT 30`)
      .all(Number(id != null), account, message.kind, message.conversation, JSON.stringify(blocked), JSON.stringify(blocked),
        id ?? null, id ?? null, Number(favorites), before ?? Number.MAX_SAFE_INTEGER)
    return rows.map(row => ({ id: Number(row.id), source: String(row.source), position: Number(row.position),
      origin: String(row.origin), ordinal: Number(row.ordinal), author: String(row.author || row.sender), time: Number(row.time), mime: String(row.mime), saved: !!row.saved,
      fileId: row.handle ? String(row.handle) : undefined, face: row.face ? JSON.parse(String(row.face)) as MarketFace : undefined,
      bytes: row.bytes ? Buffer.from(row.bytes as Uint8Array) : undefined }))
  }

  favoritePicture(id: number, bytes: Buffer | null, mime: string) {
    return this.statement('UPDATE channel_picture SET favorite=?,mime=? WHERE id=?').run(bytes, mime, id).changes > 0
  }
}
