import worklet from './recorder.worklet.ts?worker&url'
import { setSettings, settings } from './settings'

/** Below it, a level is silence: a lead-out groove's noise, as the core judges it. */
export const SILENCE_DB = -50

export const db = (peak: number) => Math.max(20 * Math.log10(peak), -90)

/** The audio inputs, named once the user allowed the microphone; the first the default when the chosen one is gone. */
export async function inputs() {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
  stream.getTracks().forEach((track) => track.stop())
  const found = (await navigator.mediaDevices.enumerateDevices()).filter((device) => device.kind === 'audioinput')
  if (!found.some((device) => device.deviceId === settings().input)) setSettings({ input: found[0]?.deviceId ?? '' })
  return found
}

/**
 * An input opened raw, at the rate its audio context runs at: the browser's voice processing would ruin a record,
 * and Chrome hands at most the channels the system reports, often two whatever the interface has.
 */
export class Recorder {
  private chunks: Float32Array[] = []
  private on = false

  private constructor(
    private readonly context: AudioContext,
    private readonly stream: MediaStream,
    readonly channels: number,
    onBlock: (peaks: number[]) => void,
    node: AudioWorkletNode,
    private readonly monitor?: GainNode,
  ) {
    node.port.onmessage = ({ data }: MessageEvent<{ frames: Float32Array; peaks: number[] }>) => {
      if (this.on) this.chunks.push(data.frames)
      onBlock(data.peaks)
    }
  }

  get recording() {
    return this.on
  }

  set recording(on: boolean) {
    this.on = on
    this.monitor?.gain.setValueAtTime(on ? 1 : 0, this.context.currentTime)
  }

  /** `sampleRate` 0 for the input's own; `listen` plays the input on the output while recording. */
  static async open(
    deviceId: string,
    pair: number,
    { sampleRate, listen }: { sampleRate: number; listen: boolean },
    onBlock: (peaks: number[]) => void,
  ) {
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        deviceId: { exact: deviceId },
        echoCancellation: false,
        noiseSuppression: false,
        autoGainControl: false,
        channelCount: { ideal: 2 * (pair + 1) },
        ...(sampleRate && { sampleRate: { ideal: sampleRate } }),
      },
    })
    // At the input's own rate when the browser tells it: else Chrome resamples it to the output's.
    const context = new AudioContext({ sampleRate: stream.getAudioTracks()[0].getSettings().sampleRate })
    await context.audioWorklet.addModule(worklet)
    const source = context.createMediaStreamSource(stream)
    const channels = stream.getAudioTracks()[0].getSettings().channelCount ?? source.channelCount
    const node = new AudioWorkletNode(context, 'rip-recorder', {
      numberOfOutputs: 0,
      channelCount: channels,
      channelCountMode: 'explicit',
      channelInterpretation: 'discrete',
      processorOptions: { pair },
    })
    source.connect(node)
    const monitor = listen ? new GainNode(context, { gain: 0 }) : undefined
    if (monitor) source.connect(monitor).connect(context.destination)
    return new Recorder(context, stream, channels, onBlock, node, monitor)
  }

  get rate() {
    return this.context.sampleRate
  }

  /** The frames recorded, interleaved stereo. */
  take() {
    const frames = new Float32Array(this.chunks.reduce((sum, chunk) => sum + chunk.length, 0))
    let at = 0
    for (const chunk of this.chunks) {
      frames.set(chunk, at)
      at += chunk.length
    }
    this.chunks = []
    this.recording = false
    return frames
  }

  async close() {
    this.stream.getTracks().forEach((track) => track.stop())
    await this.context.close()
  }
}
