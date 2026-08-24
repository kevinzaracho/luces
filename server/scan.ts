import { Discovery } from './discovery.ts';

const secs = Number(process.argv[2] ?? 12);
const d = new Discovery().start();
console.log(`Escuchando UDP 6666/6667/7000 durante ${secs}s...`);
d.on('device', (f) => console.log(`  + ${f.id}  ip=${f.ip}  v${f.version}  product=${f.productKey ?? '?'}`));
setTimeout(() => {
  d.stop();
  console.log(`\n${d.found.size} dispositivo(s) encontrados.`);
  process.exit(0);
}, secs * 1000);
