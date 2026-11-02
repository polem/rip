/** Hands the input's chosen channel pair to the page, interleaved, a block at a time, with each block's peaks. */

declare class AudioWorkletProcessor {
  readonly port: MessagePort
}
declare function registerProcessor(
  name: string,
  processor: new (options: { processorOptions: { pair: number } }) => AudioWorkletProcessor,
): void

const BLOCK = 4096

class Recorder extends AudioWorkletProcessor {
  private readonly pair: number
  private block = new Float32Array(2 * BLOCK)
  private filled = 0
  private peaks = [0, 0]

  constructor(options: { processorOptions: { pair: number } }) {
    super()
    this.pair = options.processorOptions.pair
    this.port.onmessage = () => this.post(true)
  }

  /** Hands the block, short when `flushed` as asked when the recording stops. */
  private post(flushed: boolean) {
    const frames = this.block.subarray(0, 2 * this.filled)
    this.port.postMessage({ frames, peaks: this.peaks, flushed }, [this.block.buffer])
    this.block = new Float32Array(2 * BLOCK)
    this.filled = 0
    this.peaks = [0, 0]
  }

  process([input]: Float32Array[][]) {
    // A mono input's one channel goes to both sides.
    const left = input[2 * this.pair] ?? input[0]
    const right = input[2 * this.pair + 1] ?? left
    if (!left) return true
    for (let i = 0; i < left.length; i++) {
      this.block[2 * this.filled] = left[i]
      this.block[2 * this.filled + 1] = right[i]
      this.peaks[0] = Math.max(this.peaks[0], Math.abs(left[i]))
      this.peaks[1] = Math.max(this.peaks[1], Math.abs(right[i]))
      if (++this.filled === BLOCK) this.post(false)
    }
    return true
  }
}

registerProcessor('rip-recorder', Recorder)
