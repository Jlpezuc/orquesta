// Captura del micrófono para el dictado: manda bloques de 100 ms de audio mono.
class Rec extends AudioWorkletProcessor {
  constructor() { super(); this.buf = new Float32Array(sampleRate / 10); this.n = 0; }
  process([input]) {
    const ch = input[0];
    if (ch) {
      for (const x of ch) {
        this.buf[this.n++] = x;
        if (this.n === this.buf.length) { this.port.postMessage(this.buf.slice()); this.n = 0; }
      }
    }
    return true;
  }
}
registerProcessor('rec', Rec);
