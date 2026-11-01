const MAX32 = 0xffffffff
const UTF8_AND_DESCRIPTOR = 0x0808

const CRC_TABLE = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1
  return n
})

/** The CRC-32 of the bytes `crc` was run over, then of `bytes`: start from 0. */
export function crc32(bytes: Uint8Array, crc = 0) {
  crc = ~crc
  for (let i = 0; i < bytes.length; i++) crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8)
  return ~crc >>> 0
}

/** Little-endian fields, each a value and its size in bytes. */
function fields(...values: [number, 2 | 4 | 8][]) {
  const bytes = new Uint8Array(values.reduce((sum, [, size]) => sum + size, 0))
  const view = new DataView(bytes.buffer)
  let at = 0
  for (const [value, size] of values) {
    if (size === 2) view.setUint16(at, value, true)
    else if (size === 4) view.setUint32(at, value, true)
    else view.setBigUint64(at, BigInt(value), true)
    at += size
  }
  return bytes
}

const concat = (...parts: Uint8Array[]) => {
  const bytes = new Uint8Array(parts.reduce((sum, p) => sum + p.length, 0))
  parts.reduce((at, p) => (bytes.set(p, at), at + p.length), 0)
  return bytes
}

interface Entry {
  name: Uint8Array
  crc: number
  size: number
  offset: number
}

/**
 * A zip written as it goes, its files stored: FLAC and ALAC compress no further. Each file's CRC is taken as it
 * streams and follows it in a data descriptor; ZIP64 only where a size, an offset or the count needs it.
 */
export class Zip {
  private at = 0
  private readonly entries: Entry[] = []
  private readonly time: number
  private readonly date: number

  constructor(
    private readonly sink: (bytes: Uint8Array) => unknown,
    now = new Date(),
  ) {
    this.time = (now.getHours() << 11) | (now.getMinutes() << 5) | (now.getSeconds() >> 1)
    this.date = ((now.getFullYear() - 1980) << 9) | ((now.getMonth() + 1) << 5) | now.getDate()
  }

  /** Adds the file at `path`, `size` bytes long, as `chunks` hand them. */
  async add(path: string, size: number, chunks: AsyncIterable<Uint8Array> | Iterable<Uint8Array>) {
    const name = new TextEncoder().encode(path)
    const offset = this.at
    const zip64 = size >= MAX32
    const extra = zip64 ? fields([1, 2], [16, 2], [0, 8], [0, 8]) : new Uint8Array()
    await this.put(
      concat(
        fields(
          [0x04034b50, 4],
          [zip64 ? 45 : 20, 2],
          [UTF8_AND_DESCRIPTOR, 2],
          [0, 2],
          [this.time, 2],
          [this.date, 2],
          [0, 4],
          [zip64 ? MAX32 : 0, 4],
          [zip64 ? MAX32 : 0, 4],
          [name.length, 2],
          [extra.length, 2],
        ),
        name,
        extra,
      ),
    )
    let crc = 0
    let written = 0
    for await (const chunk of chunks) {
      crc = crc32(chunk, crc)
      written += chunk.length
      await this.put(chunk)
    }
    if (written !== size) throw new Error(`${path}: ${written} bytes of ${size}`)
    const length = zip64 ? 8 : 4
    await this.put(fields([0x08074b50, 4], [crc, 4], [size, length], [size, length]))
    this.entries.push({ name, crc, size, offset })
  }

  /** Writes the central directory: the zip is whole. */
  async finish() {
    const start = this.at
    for (const { name, crc, size, offset } of this.entries) {
      const big = [size >= MAX32, size >= MAX32, offset >= MAX32]
      const values = [size, size, offset].filter((_, i) => big[i])
      const extra = values.length
        ? fields([1, 2], [8 * values.length, 2], ...values.map((v) => [v, 8] as [number, 8]))
        : new Uint8Array()
      const version = values.length ? 45 : 20
      await this.put(
        concat(
          fields(
            [0x02014b50, 4],
            [version, 2],
            [version, 2],
            [UTF8_AND_DESCRIPTOR, 2],
            [0, 2],
            [this.time, 2],
            [this.date, 2],
            [crc, 4],
            [Math.min(size, MAX32), 4],
            [Math.min(size, MAX32), 4],
            [name.length, 2],
            [extra.length, 2],
            [0, 2],
            [0, 2],
            [0, 2],
            [0, 4],
            [Math.min(offset, MAX32), 4],
          ),
          name,
          extra,
        ),
      )
    }
    const size = this.at - start
    const count = this.entries.length
    if (start >= MAX32 || size >= MAX32 || count >= 0xffff) {
      const record = this.at
      await this.put(
        fields(
          [0x06064b50, 4],
          [44, 8],
          [45, 2],
          [45, 2],
          [0, 4],
          [0, 4],
          [count, 8],
          [count, 8],
          [size, 8],
          [start, 8],
        ),
      )
      await this.put(fields([0x07064b50, 4], [0, 4], [record, 8], [1, 4]))
    }
    await this.put(
      fields(
        [0x06054b50, 4],
        [0, 2],
        [0, 2],
        [Math.min(count, 0xffff), 2],
        [Math.min(count, 0xffff), 2],
        [Math.min(size, MAX32), 4],
        [Math.min(start, MAX32), 4],
        [0, 2],
      ),
    )
  }

  private async put(bytes: Uint8Array) {
    await this.sink(bytes)
    this.at += bytes.length
  }
}
