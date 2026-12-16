#!/usr/bin/env node
// Sims 4 Gallery -> Tray file downloader (no game / no EA login needed)
// Reverse engineered endpoints:
//   search:  https://drop-api.ea.com/ugx/the-sims-4/list-items?locale=en&search=...
//   metadata:https://thesims-api.ea.com/api/gallery/v1/sims/{base64-slug}
//   payload: http://sims4cdn.ea.com/content-prod.ts4/prod/{folder}/{guid}.dat
//   images:  https://athena.thesims.com/v2/images/{type-1}/{folder}/{guid}/{idx}.jpg
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const protobuf = require('protobufjs');
const Long = protobuf.util.Long || require('long');

const ROOT = protobuf.Root.fromJSON(JSON.parse(fs.readFileSync(new URL('./bundle.min.json', import.meta.url))));
const TRAY_ITEM_URL = 'https://thesims-api.ea.com/api/gallery/v1/sims/{UUID}';
const DATA_ITEM_URL = 'http://sims4cdn.ea.com/content-prod.ts4/prod/{FOLDER}/{GUID}.dat';
const IMAGE_URL = 'https://athena.thesims.com/v2/images/{TYPE}/{FOLDER}/{GUID}/{INDEX}.jpg';
const LIST_URL = 'https://drop-api.ea.com/ugx/the-sims-4/list-items';
const EXCHANGE_HOUSEHOLD = 1, EXCHANGE_BLUEPRINT = 2, EXCHANGE_ROOM = 3;
const EXTENSIONS = {
  [EXCHANGE_HOUSEHOLD]: { data: 'householdbinary', extra: ['hhi', 'sgi'] },
  [EXCHANGE_BLUEPRINT]: { data: 'blueprint', extra: ['bpi', 'bpi'] },
  [EXCHANGE_ROOM]: { data: 'room', extra: ['rmi', null] },
};
const LONG_TYPES = ['sint64', 'uint64', 'int64', 'sfixed64', 'fixed64'];
const BIG_WIDTH = 591, BIG_HEIGHT = 394, SMALL_WIDTH = 300, SMALL_HEIGHT = 200;

const UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130 Safari/537.36';

async function http(url, { binary = false, headers = {} } = {}) {
  const res = await fetch(url, { headers: { 'User-Agent': UA, ...headers } });
  if (!res.ok) throw new Error(`HTTP ${res.status} on ${url}`);
  return binary ? Buffer.from(await res.arrayBuffer()) : res.json();
}

function uuid2Guid(uuid) {
  if (/^[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$/i.test(uuid)) return uuid.toUpperCase();
  const hex = Buffer.from(uuid.replace(/-/g, '+').replace(/_/g, '/'), 'base64').toString('hex').toUpperCase();
  if (hex.length !== 32) throw new Error(`Invalid UUID: ${uuid}`);
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-');
}

function getFolder(guid) {
  let h = 2166136261;
  for (let i = 0; i < guid.length; i++) {
    h += (h << 1) + (h << 4) + (h << 7) + (h << 8) + (h << 24);
    h ^= guid.charCodeAt(i);
  }
  return '0x' + ('00000000' + ((h >>> 0) % 1e4).toString(16)).slice(-8);
}

function randomId() {
  return Long.fromBits((Math.floor(Math.random() * 0xffffffff) + 1) >>> 0, Math.floor(Math.random() * 0xffffffff) >>> 0, true);
}

function coerceScalar(val, fieldType) {
  if (!LONG_TYPES.includes(fieldType)) return val;
  if (val === undefined || val === null) return Long.fromValue(0);
  if (Long.isLong(val)) return val;
  try {
    return typeof val === 'string'
      ? Long.fromString(val, fieldType === 'uint64' || fieldType === 'fixed64')
      : Long.fromValue(val);
  } catch { return Long.fromValue(0); }
}

function parseMessageObj(obj, className) {
  const msgClass = ROOT.lookupType(className);
  const parsed = {};
  for (const key of Object.keys(obj)) {
    const snakeKey = key.replace(/[A-Z]/g, c => `_${c.toLowerCase()}`);
    const fieldKey = msgClass.fields[key] ? key : msgClass.fields[snakeKey] ? snakeKey : null;
    if (!fieldKey) continue;
    const field = msgClass.fields[fieldKey];
    const val = obj[key];
    if (Array.isArray(val)) {
      parsed[fieldKey] = val.map(v =>
        typeof v === 'object' && v !== null ? parseMessageObj(v, field.type)[0] : coerceScalar(v, field.type));
    } else if (typeof val === 'object' && val !== null) {
      parsed[fieldKey] = parseMessageObj(val, field.type)[0];
    } else {
      let isEnum = false;
      try {
        const enumType = ROOT.lookupEnum(field.type);
        if (enumType && typeof val === 'string') {
          parsed[fieldKey] = enumType.values[val.split('.').pop()];
          isEnum = true;
        }
      } catch {}
      if (!isEnum) parsed[fieldKey] = coerceScalar(val, field.type);
    }
  }
  if (className.includes('WebTraitTracker')) {
    for (const f of ['icon_key', 'cas_selected_icon_key', 'icon', 'icon_high_res']) {
      if (!msgClass.fields[f]) continue;
      if (!parsed[f] || typeof parsed[f] !== 'object') {
        parsed[f] = { type: 0, group: 0, instance: Long.fromValue(0) };
      } else {
        if (!Long.isLong(parsed[f].instance)) parsed[f].instance = Long.fromValue(0);
        parsed[f].type ??= 0; parsed[f].group ??= 0;
      }
    }
  }
  for (const [fieldName, field] of Object.entries(msgClass.fields)) {
    if (parsed[fieldName] !== undefined && parsed[fieldName] !== null) {
      if (field.type?.includes('ResourceKey')) {
        const rk = parsed[fieldName];
        if (rk && !Long.isLong(rk.instance)) rk.instance = coerceScalar(rk.instance, 'uint64');
      }
      continue;
    }
    if (field.repeated) parsed[fieldName] = [];
    else if (LONG_TYPES.includes(field.type)) parsed[fieldName] = Long.fromValue(0);
    else if (['uint32', 'int32', 'float', 'double'].includes(field.type)) parsed[fieldName] = 0;
    else if (field.type === 'bool') parsed[fieldName] = false;
  }
  return [parsed, msgClass];
}

async function getTrayItem(uuid) {
  const message = await http(TRAY_ITEM_URL.replace('{UUID}', encodeURIComponent(uuid)), {
    headers: { 'Accept-Language': 'en-US,en;q=0.9' },
  });
  if (!message || message.error !== undefined) throw new Error('API error: item hidden or removed');
  const [parsedMessage, messageClass] = parseMessageObj(message, 'EA.Sims4.Network.TrayMetadata');
  parsedMessage.type ??= EXCHANGE_HOUSEHOLD;
  parsedMessage.id = randomId();
  let additional = 0;
  if (parsedMessage.type === EXCHANGE_BLUEPRINT) {
    additional = parsedMessage.metadata.bp_metadata.num_thumbnails - 1;
  } else if (parsedMessage.type === EXCHANGE_HOUSEHOLD) {
    const sims = parsedMessage.metadata?.hh_metadata?.sim_data || [];
    additional = sims.length > 0 ? sims.length : 1;
    sims.forEach((sim, i) => { sim.id = parsedMessage.id.add(i + 1); });
  }
  const encoded = messageClass.encode(parsedMessage).finish();
  const prefix = Buffer.alloc(8);
  prefix.writeUInt32LE(encoded.length, 4);
  const trayItem = Buffer.concat([prefix, Buffer.from(encoded)]);
  return { trayItem, type: parsedMessage.type, id: parsedMessage.id, additional,
           author: parsedMessage.modifier_name || parsedMessage.creator_name || 'unknown',
           title: parsedMessage.name || 'unknown' };
}

async function getDataItem(guid, folder, type, id) {
  const response = await http(DATA_ITEM_URL.replace('{FOLDER}', folder).replace('{GUID}', guid), { binary: true });
  if (type !== EXCHANGE_HOUSEHOLD) return response;
  const messageClass = ROOT.lookupType('EA.Sims4.Network.FamilyData');
  if (response.byteLength < 8) return response;
  const len = response.readUInt32LE(4);
  if (response.byteLength < 8 + len) return response;
  let message;
  try { message = messageClass.decode(new Uint8Array(response, 8, len)); } catch { return response; }
  const prefix = response.subarray(0, 4);
  const suffix = response.subarray(8 + len);
  const sims = message.family_account.sim;
  const idMap = {};
  sims.forEach((sim, i) => { idMap[sim.sim_id.toString()] = id.add(i + 1); });
  sims.forEach(sim => {
    sim.sim_id = idMap[sim.sim_id.toString()];
    sim.significant_other = idMap[sim.significant_other?.toString()];
    sim.attributes?.genealogy_tracker?.family_relations?.forEach(r => {
      const newId = idMap[r.sim_id.toString()];
      if (newId) r.sim_id = newId;
    });
  });
  let edited;
  try { edited = Buffer.from(messageClass.encode(message).finish()); } catch { return response; }
  const out = Buffer.alloc(8 + edited.length + suffix.length);
  prefix.copy(out, 0);
  out.writeUInt32LE(edited.length, 4);
  edited.copy(out, 8);
  suffix.copy(out, 8 + edited.length);
  return out;
}

function jpegSize(buf) {
  let i = 2;
  while (i < buf.length) {
    if (buf[i] !== 0xff) { i++; continue; }
    const m = buf[i + 1], len = buf.readUInt16BE(i + 2);
    if (m >= 0xc0 && m <= 0xc2) return { h: buf.readUInt16BE(i + 5), w: buf.readUInt16BE(i + 7) };
    i += 2 + len;
  }
  throw new Error('bad jpeg');
}

function makeThumb(buf, type, i) {
  const { w: iw, h: ih } = jpegSize(buf);
  let width, height;
  if (type === EXCHANGE_BLUEPRINT || (type === EXCHANGE_HOUSEHOLD && i > 0)) {
    width = Math.round(ih * BIG_WIDTH / BIG_HEIGHT);
    height = ih;
  } else { width = BIG_WIDTH; height = BIG_HEIGHT; }
  const x = Math.max(0, Math.round((iw - width) / 2));
  const y = Math.max(0, Math.round((ih - height) / 2));
  const cw = Math.min(width, iw - x), ch = Math.min(height, ih - y);
  const tmpIn = path.join(os.tmpdir(), `s4_${crypto.randomBytes(4).toString('hex')}.jpg`);
  const tmpOut = tmpIn + '.out.jpg';
  fs.writeFileSync(tmpIn, buf);
  const crop = `crop=${cw}:${ch}:${x}:${y}`;
  const out = {};
  try {
    for (const [key, w, h] of [['big', BIG_WIDTH, BIG_HEIGHT], ['small', SMALL_WIDTH, SMALL_HEIGHT]]) {
      if (key === 'small' && i !== 0) continue;
      execFileSync('ffmpeg', ['-y', '-loglevel', 'error', '-i', tmpIn, '-vf', `${crop},scale=${w}:${h}`, '-q:v', '2', tmpOut]);
      out[key] = fs.readFileSync(tmpOut);
    }
  } finally {
    fs.rmSync(tmpIn, { force: true }); fs.rmSync(tmpOut, { force: true });
  }
  return out;
}

async function getImageUrls(tray, guid, folder, type) {
  const urls = [];
  for (let i = 0; i <= tray.additional; i++) {
    const u = IMAGE_URL.replace('{FOLDER}', folder).replace('{GUID}', guid)
      .replace('{TYPE}', String(type - 1)).replace('{INDEX}', String(i).padStart(2, '0'));
    urls.push(u);
  }
  return urls;
}

function generateName(group, id, ext) {
  return `0x${group.toString(16).padStart(8, '0')}!0x${id.toString(16).padStart(16, '0')}.${ext}`;
}

// --- minimal STORE zip writer ---
function crc32(buf) {
  let c, crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = (crc ^ buf[i]) & 0xff;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crc = (crc >>> 8) ^ c;
  }
  return (crc ^ 0xffffffff) >>> 0;
}
function makeZip(entries) {
  const parts = [], central = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const nm = Buffer.from(name);
    const crc = crc32(data);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0); lh.writeUInt16LE(20, 4); lh.writeUInt16LE(0, 6);
    lh.writeUInt16LE(0, 8); lh.writeUInt16LE(0, 10); lh.writeUInt16LE(0, 12);
    lh.writeUInt32LE(crc, 14); lh.writeUInt32LE(data.length, 18); lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(nm.length, 26); lh.writeUInt16LE(0, 28);
    parts.push(lh, nm, data);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0); ch.writeUInt16LE(20, 4); ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0, 8); ch.writeUInt16LE(0, 10); ch.writeUInt16LE(0, 12);
    ch.writeUInt16LE(0, 14); ch.writeUInt32LE(crc, 16); ch.writeUInt32LE(data.length, 20);
    ch.writeUInt32LE(data.length, 24); ch.writeUInt16LE(nm.length, 28);
    ch.writeUInt32LE(offset, 42);
    central.push(ch, nm);
    offset += 30 + nm.length + data.length;
  }
  const cd = Buffer.concat(central);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0); eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10); eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, cd, eocd]);
}

async function downloadItem(slug, { outDir = '.', zip = true, quiet = false } = {}) {
  const guid = uuid2Guid(slug);
  const folder = getFolder(guid);
  const tray = await getTrayItem(slug);
  const ext = EXTENSIONS[tray.type] || { data: 'blueprint', extra: ['bpi', 'bpi'] };
  const files = [];
  files.push({ name: generateName(tray.type, tray.id, 'trayitem'), data: tray.trayItem });
  const dataItem = await getDataItem(guid, folder, tray.type, tray.id);
  files.push({ name: generateName(0, tray.id, ext.data), data: dataItem });

  // images
  const imgBufs = [];
  const urls = await getImageUrls(tray, guid, folder, tray.type);
  for (let i = 0; i < urls.length; i++) {
    try {
      const b = await http(urls[i], { binary: true });
      imgBufs.push(b);
    } catch (e) {
      imgBufs.push(null);
    }
  }
  const imgs = [];
  imgBufs.forEach((b, i) => {
    if (!b) return;
    try {
      const t = makeThumb(b, tray.type, i);
      if (i === 0) imgs.push(t.small);
      imgs.push(t.big);
    } catch (e) {
      if (!quiet) console.warn(`  thumb ${i}: ${e.message}`);
    }
  });
  imgs.forEach((data, i) => {
    let group = i === 0 ? 2 : 3;
    let extension = i < 2 ? ext.extra[0] : ext.extra[1];
    let newId = tray.id;
    if (i >= 2) {
      const j = i - 1;
      group += (1 << (4 * tray.type)) * j;
      if (tray.type === EXCHANGE_HOUSEHOLD) newId = newId.add(j);
    }
    if (extension) files.push({ name: generateName(group, newId, extension), data });
  });

  const safe = s => s.replace(/\s+/g, '_').replace(/[^a-z0-9.\-=_]/gi, '');
  const baseName = [safe(tray.author), '0x' + tray.type.toString(16).padStart(8, '0'), safe(tray.title),
                    slug.replace(/\+/g, '-').replace(/\//g, '_')].join('__');

  if (zip) {
    const dir = path.resolve(outDir);
    fs.mkdirSync(dir, { recursive: true });
    const zipPath = path.join(dir, baseName + '.zip');
    fs.writeFileSync(zipPath, makeZip(files));
    if (!quiet) console.log(`OK  ${tray.title} (${tray.author}) -> ${zipPath} [${files.length} files]`);
    return zipPath;
  }
  const dir = path.resolve(outDir, baseName);
  fs.mkdirSync(dir, { recursive: true });
  for (const f of files) fs.writeFileSync(path.join(dir, f.name), f.data);
  if (!quiet) console.log(`OK  ${tray.title} (${tray.author}) -> ${dir} [${files.length} files]`);
  return dir;
}

async function searchItems(q, { locale = 'en', page } = {}) {
  const url = LIST_URL + '?' + new URLSearchParams({ locale, search: q, ...(page ? { page: String(page) } : {}) });
  const d = await http(url, { headers: { Referer: 'https://www.ea.com/', Origin: 'https://www.ea.com' } });
  return d.data?.items || [];
}

function parseArgs(argv) {
  const a = { _: [] };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i].startsWith('--')) {
      const k = argv[i].slice(2);
      const v = argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[++i] : true;
      if (k === 'slug') { a.slug = [].concat(a.slug || [], v); } else a[k] = v;
    } else a._.push(argv[i]);
  }
  return a;
}

const args = parseArgs(process.argv.slice(2));
const outDir = args.out || '.';

if (args.search) {
  const items = await searchItems(args.search, { locale: args.locale || 'en', page: args.page });
  for (const it of items) {
    if (args.type && it.type !== args.type) continue;
    if (args.creator && it.creatorName.toLowerCase() !== String(args.creator).toLowerCase()) continue;
    console.log(`${it.type}\t${it.name}\t${it.creatorName}\t${it.slug}\tdl:${it.downloadsCount}`);
  }
} else if (args.slug || args._.length) {
  const slugs = [...(args.slug ? [].concat(args.slug) : []), ...args._];
  for (const s of slugs) {
    try { await downloadItem(s, { outDir, zip: !args.folder, quiet: !!args.quiet }); }
    catch (e) { console.error(`FAIL ${s}: ${e.message}`); process.exitCode = 1; }
  }
} else {
  console.log(`usage:
  node download.mjs --search "Christmas Train" [--creator BunnyKarli] [--type lot]
  node download.mjs --slug <base64-slug> [--slug ...] [--out DIR] [--folder]
`);
}
