// Optional asset importer. Only rerun when updating bas3line/ascii.
import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { gzipSync } from 'node:zlib'

const dir = resolve(process.argv[2], 'src/pieces')
for (const file of readdirSync(dir).sort()) {
  const path = join(dir, file)
  if (!file.endsWith('.ts') || !readFileSync(path,'utf8').includes('category: "scenes"')) continue
  const {meta, default: create} = await import(pathToFileURL(path))
  if (meta?.category !== 'scenes') continue
  if (meta.cols !== 200 || meta.rows !== 100 || meta.palette.length > 64) throw Error(file)
  const rgb = hex => Buffer.from(hex.slice(1), 'hex')
  const ground = rgb(meta.ground)
  // 256 RGB entries, followed by successive XOR differences at 10 fps.
  const palette = Buffer.alloc(768)
  meta.palette.forEach((hex,i) => {
    for (const [j,k] of [0,.26,.62,1].entries())
      rgb(hex).forEach((v,c) => palette[12*i+3*j+c] = Math.round(ground[c]*(1-k)+v*k))
  })
  const frame = create(), color = new Uint8Array(20000), prev = Buffer.alloc(20000)
  const frames = []
  for (let t = 0; t < 160; t++) {
    const dots = frame(t/10,{color}).replaceAll('\n','')
    if (dots.length !== prev.length) throw Error(file)
    const delta = Buffer.alloc(prev.length)
    for (let i = 0; i < prev.length; i++) {
      const dot = ' ·•●'.indexOf(dots[i])
      if (dot < 0 || color[i] >= meta.palette.length) throw Error(file)
      const value = dot ? 4*color[i]+dot : 0
      delta[i] = value ^ prev[i]
      prev[i] = value
    }
    frames.push(delta)
  }
  const data = gzipSync(Buffer.concat([palette,...frames]), {level:6})
  writeFileSync(new URL('../assets/'+file.replace(/\.ts$/,'.gz'),import.meta.url),data)
  console.log(file,data.length)
}
