import { invoke } from '@tauri-apps/api/core'
import { DocumentScanner } from 'opencv-document-scanner'
import type * as OpenCv from '@techstark/opencv-js'

export type Corner = { x: number; y: number }
export type EnhanceMode = 'color' | 'grayscale' | 'document'

type Cv = typeof OpenCv
let cvPromise: Promise<Cv> | null = null

export const fullImageCorners = (): Corner[] => [
  { x: 0, y: 0 }, { x: 1, y: 0 }, { x: 1, y: 1 }, { x: 0, y: 1 },
]

function openCv(): Promise<Cv> {
  if (cvPromise) return cvPromise
  cvPromise = new Promise<Cv>((resolve, reject) => {
    const script = document.createElement('script')
    const timeout = window.setTimeout(() => reject(new Error('图像处理组件加载超时')), 30000)
    script.src = new URL('./opencv/opencv.js', document.baseURI).href
    script.onload = async () => {
      try {
        const scope = window as Window & { cv?: Cv | Promise<Cv> }
        const raw = scope.cv
        if (!raw) throw new Error('OpenCV 未初始化')
        const cv = typeof raw.then === 'function' ? await raw : raw
        if (cv.Mat) { scope.cv = cv; window.clearTimeout(timeout); resolve(cv); return }
        cv.onRuntimeInitialized = () => { scope.cv = cv; window.clearTimeout(timeout); resolve(cv) }
      } catch (error) { window.clearTimeout(timeout); reject(error) }
    }
    script.onerror = () => { window.clearTimeout(timeout); reject(new Error('无法加载本地图像处理组件')) }
    document.head.appendChild(script)
  }).catch(error => { cvPromise = null; throw error })
  return cvPromise
}

export async function loadPrintImage(path: string): Promise<{ image: HTMLImageElement; url: string }> {
  const encoded = await invoke<string>('batch_print_image_data', { path })
  const binary = atob(encoded)
  const bytes = Uint8Array.from(binary, char => char.charCodeAt(0))
  const url = URL.createObjectURL(new Blob([bytes]))
  try {
    const image = new Image()
    image.src = url
    await image.decode()
    return { image, url }
  } catch (error) { URL.revokeObjectURL(url); throw error }
}

export async function detectDocument(image: HTMLImageElement): Promise<{ corners: Corner[]; detected: boolean }> {
  await openCv()
  const scale = Math.min(1, 1400 / Math.max(image.naturalWidth, image.naturalHeight))
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale))
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale))
  canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height)
  try {
    const scanner = new DocumentScanner()
    for (const useCanny of [false, true]) {
      try {
        const points = scanner.detect(canvas, { useCanny })
        if (points.length !== 4 || points.some(point => !point || !Number.isFinite(point.x) || !Number.isFinite(point.y))) continue
        const corners = points.map(point => ({ x: point.x / canvas.width, y: point.y / canvas.height }))
        const area = Math.abs(corners.reduce((sum, point, index) => {
          const next = corners[(index + 1) % 4]
          return sum + point.x * next.y - next.x * point.y
        }, 0)) / 2
        if (area >= 0.18 && corners.every(point => point.x >= 0 && point.x <= 1 && point.y >= 0 && point.y <= 1)) {
          return { corners, detected: true }
        }
      } catch { /* Try the alternative detector before falling back to manual corners. */ }
    }
    return { corners: fullImageCorners(), detected: false }
  } catch { return { corners: fullImageCorners(), detected: false } }
}

export async function enhanceDocument(image: HTMLImageElement, corners: Corner[], mode: EnhanceMode): Promise<string> {
  const cv = await openCv()
  const ratio = Math.min(1, 6000 / Math.max(image.naturalWidth, image.naturalHeight))
  const input = document.createElement('canvas')
  input.width = Math.round(image.naturalWidth * ratio)
  input.height = Math.round(image.naturalHeight * ratio)
  input.getContext('2d')!.drawImage(image, 0, 0, input.width, input.height)
  const positions = corners.map(point => ({ x: point.x * input.width, y: point.y * input.height }))
  const distance = (a: Corner, b: Corner) => Math.hypot(a.x - b.x, a.y - b.y)
  const width = Math.max(50, Math.round(Math.max(distance(positions[0], positions[1]), distance(positions[3], positions[2]))))
  const height = Math.max(50, Math.round(Math.max(distance(positions[0], positions[3]), distance(positions[1], positions[2]))))
  if (width * height > 30_000_000) throw new Error('裁切区域过大，请缩小图片后重试')
  const mats: Array<{ delete(): void }> = []
  const track = <T extends { delete(): void }>(mat: T): T => { mats.push(mat); return mat }
  try {
    const source = track(cv.imread(input))
    const src = track(cv.matFromArray(4, 1, cv.CV_32FC2, positions.flatMap(point => [point.x, point.y])))
    const dst = track(cv.matFromArray(4, 1, cv.CV_32FC2, [0, 0, width, 0, width, height, 0, height]))
    const transform = track(cv.getPerspectiveTransform(src, dst))
    const warped = track(new cv.Mat())
    cv.warpPerspective(source, warped, transform, new cv.Size(width, height), cv.INTER_CUBIC, cv.BORDER_CONSTANT, new cv.Scalar(255, 255, 255, 255))
    let output = warped
    if (mode === 'document') {
      const gray = track(new cv.Mat())
      output = track(new cv.Mat())
      cv.cvtColor(warped, gray, cv.COLOR_RGBA2GRAY)
      cv.adaptiveThreshold(gray, output, 255, cv.ADAPTIVE_THRESH_GAUSSIAN_C, cv.THRESH_BINARY, 31, 12)
    } else {
      const base = mode === 'grayscale' ? track(new cv.Mat()) : warped
      if (mode === 'grayscale') cv.cvtColor(warped, base, cv.COLOR_RGBA2GRAY)
      const blurred = track(new cv.Mat())
      output = track(new cv.Mat())
      cv.GaussianBlur(base, blurred, new cv.Size(0, 0), 1.2)
      cv.addWeighted(base, 1.35, blurred, -0.35, 12, output)
    }
    const canvas = document.createElement('canvas')
    cv.imshow(canvas, output)
    const data = canvas.toDataURL('image/png')
    if (data.length > 40_000_000) throw new Error('处理后的图片过大，请缩小原图后重试')
    return data
  } finally { mats.reverse().forEach(mat => mat.delete()) }
}
