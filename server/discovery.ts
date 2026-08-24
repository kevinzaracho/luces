/**
 * Descubrimiento LAN de dispositivos Tuya por UDP.
 *  - 6666: v3.1, JSON plano
 *  - 6667: v3.3/3.4, formato 55AA, AES-128-ECB con la UDP key
 *  - 7000: v3.5, formato 6699, AES-128-GCM con la UDP key (AAD = header)
 * Los v3.5 responden cuando alguien manda un broadcast "from app" a 7000.
 */
import dgram from 'node:dgram';
import { EventEmitter } from 'node:events';
import { createCipheriv, createDecipheriv, createHash, randomBytes } from 'node:crypto';
import { networkInterfaces } from 'node:os';

const UDP_KEY = createHash('md5').update('yGAdlopoPVldABfn').digest();
const PREFIX_55AA = 0x000055aa;
const PREFIX_6699 = 0x00006699;
const SUFFIX_6699 = Buffer.from([0, 0, 0x99, 0x66]);
const CMD_REQ_DEVINFO = 0x25;

export type Found = {
  id: string;
  ip: string;
  version: string;
  productKey?: string;
  uuid?: string;
  lastSeen: number;
};

function stripRetcode(payload: Buffer): Buffer {
  if (payload.length > 4 && payload[0] !== 0x7b && payload[4] === 0x7b) return payload.subarray(4);
  return payload;
}

function decode55AA(buf: Buffer): string | null {
  if (buf.length < 24 || buf.readUInt32BE(0) !== PREFIX_55AA) return null;
  const len = buf.readUInt32BE(12);
  let payload = buf.subarray(16, 16 + len - 8); // sin crc(4) + suffix(4)
  payload = stripRetcode(payload);
  if (payload[0] === 0x7b) return payload.toString('utf8');
  const d = createDecipheriv('aes-128-ecb', UDP_KEY, null);
  return Buffer.concat([d.update(payload), d.final()]).toString('utf8');
}

function decode6699(buf: Buffer): string | null {
  if (buf.length < 18 + 12 + 16 || buf.readUInt32BE(0) !== PREFIX_6699) return null;
  const len = buf.readUInt32BE(14);
  const iv = buf.subarray(18, 30);
  const ct = buf.subarray(30, 18 + len - 16);
  const tag = buf.subarray(18 + len - 16, 18 + len);
  const d = createDecipheriv('aes-128-gcm', UDP_KEY, iv);
  d.setAAD(buf.subarray(4, 18));
  d.setAuthTag(tag);
  const payload = stripRetcode(Buffer.concat([d.update(ct), d.final()]));
  return payload.toString('utf8').replace(/\0+$/, '');
}

function encode6699(cmd: number, payload: Buffer) {
  const header = Buffer.alloc(18);
  header.writeUInt32BE(PREFIX_6699, 0);
  header.writeUInt16BE(0, 4);
  header.writeUInt32BE(0, 6);
  header.writeUInt32BE(cmd, 10);
  header.writeUInt32BE(12 + payload.length + 16, 14);
  const iv = randomBytes(12);
  const c = createCipheriv('aes-128-gcm', UDP_KEY, iv);
  c.setAAD(header.subarray(4, 18));
  const ct = Buffer.concat([c.update(payload), c.final()]);
  return Buffer.concat([header, iv, ct, c.getAuthTag(), SUFFIX_6699]) as Uint8Array;
}

export function decodeBroadcast(buf: Buffer): Record<string, unknown> | null {
  try {
    const text = buf[0] === 0x7b ? buf.toString('utf8') : decode55AA(buf) ?? decode6699(buf);
    return text ? (JSON.parse(text) as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

function localBroadcasts(): { address: string; broadcast: string }[] {
  const out: { address: string; broadcast: string }[] = [];
  for (const list of Object.values(networkInterfaces())) {
    for (const ni of list ?? []) {
      if (ni.family !== 'IPv4' || ni.internal) continue;
      const ip = ni.address.split('.').map(Number);
      const mask = ni.netmask.split('.').map(Number);
      const bcast = ip.map((o, i) => (o & mask[i]) | (~mask[i] & 255)).join('.');
      out.push({ address: ni.address, broadcast: bcast });
    }
  }
  return out;
}

export class Discovery extends EventEmitter {
  found = new Map<string, Found>();
  private sockets: dgram.Socket[] = [];
  private pokeTimer?: NodeJS.Timeout;

  start() {
    for (const port of [6666, 6667, 7000]) {
      const sock = dgram.createSocket({ type: 'udp4', reuseAddr: true });
      sock.on('message', (msg, rinfo) => this.handle(msg, rinfo.address));
      sock.on('error', (e) => this.emit('log', `udp ${port}: ${e.message}`));
      sock.bind(port);
      this.sockets.push(sock);
    }
    this.poke();
    this.pokeTimer = setInterval(() => this.poke(), 6000);
    return this;
  }

  stop() {
    if (this.pokeTimer) clearInterval(this.pokeTimer);
    for (const s of this.sockets) s.close();
    this.sockets = [];
  }

  private poke() {
    for (const { address, broadcast } of localBroadcasts()) {
      const payload = encode6699(CMD_REQ_DEVINFO, Buffer.from(JSON.stringify({ from: 'app', ip: address })));
      const sock = dgram.createSocket('udp4');
      sock.bind(0, address, () => {
        sock.setBroadcast(true);
        sock.send(payload, 7000, broadcast, () => sock.close());
      });
      sock.on('error', () => sock.close());
    }
  }

  private handle(msg: Buffer, from: string) {
    const data = decodeBroadcast(msg);
    if (!data || !data.gwId) return;
    const entry: Found = {
      id: String(data.gwId),
      ip: String(data.ip ?? from),
      version: String(data.version ?? '3.1'),
      productKey: data.productKey ? String(data.productKey) : undefined,
      uuid: data.uuid ? String(data.uuid) : undefined,
      lastSeen: Date.now(),
    };
    const prev = this.found.get(entry.id);
    this.found.set(entry.id, entry);
    if (!prev || prev.ip !== entry.ip) this.emit('device', entry);
  }
}
