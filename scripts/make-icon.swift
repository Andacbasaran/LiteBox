// Renders the LiteBox macOS app icon (1024x1024 PNG) following the macOS icon grid.
// Usage: swift scripts/make-icon.swift <output.png>
import AppKit

let outPath = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon_1024.png"
let px = 1024

guard let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
) else { fatalError("bitmap") }

NSGraphicsContext.saveGraphicsState()
let ctx = NSGraphicsContext(bitmapImageRep: rep)!
NSGraphicsContext.current = ctx
let cg = ctx.cgContext

// macOS Big Sur+ icon grid: 824pt rounded square centered on 1024 canvas
let body = CGRect(x: 100, y: 100, width: 824, height: 824)
let squircle = NSBezierPath(roundedRect: body, xRadius: 185, yRadius: 185)

// Drop shadow
cg.saveGState()
cg.setShadow(offset: CGSize(width: 0, height: -10), blur: 24,
             color: NSColor.black.withAlphaComponent(0.28).cgColor)
NSColor(srgbRed: 0.02, green: 0.42, blue: 0.36, alpha: 1).setFill()
squircle.fill()
cg.restoreGState()

// Background gradient
cg.saveGState()
squircle.addClip()
let bg = NSGradient(colors: [
    NSColor(srgbRed: 0.016, green: 0.42, blue: 0.37, alpha: 1),
    NSColor(srgbRed: 0.06, green: 0.66, blue: 0.50, alpha: 1),
    NSColor(srgbRed: 0.30, green: 0.88, blue: 0.64, alpha: 1)
])!
bg.draw(in: body, angle: 90)

// Soft top highlight
let gloss = NSGradient(colors: [
    NSColor.white.withAlphaComponent(0.0),
    NSColor.white.withAlphaComponent(0.18)
])!
gloss.draw(in: CGRect(x: 100, y: 560, width: 824, height: 364), angle: 90)
cg.restoreGState()

// Isometric cube (the "box")
func face(_ pts: [CGPoint], _ alpha: CGFloat) {
    let p = NSBezierPath()
    p.move(to: pts[0])
    for pt in pts.dropFirst() { p.line(to: pt) }
    p.close()
    p.lineJoinStyle = .round
    NSColor.white.withAlphaComponent(alpha).setFill()
    p.fill()
}

let c = CGPoint(x: 512, y: 500)
let r: CGFloat = 245
let dx = r * 0.866
let top = CGPoint(x: c.x, y: c.y + r)
let ur = CGPoint(x: c.x + dx, y: c.y + r / 2)
let lr = CGPoint(x: c.x + dx, y: c.y - r / 2)
let bottom = CGPoint(x: c.x, y: c.y - r)
let ll = CGPoint(x: c.x - dx, y: c.y - r / 2)
let ul = CGPoint(x: c.x - dx, y: c.y + r / 2)

cg.saveGState()
cg.setShadow(offset: CGSize(width: 0, height: -14), blur: 30,
             color: NSColor.black.withAlphaComponent(0.22).cgColor)
face([top, ur, c, ul], 0.98)
face([ul, c, bottom, ll], 0.78)
face([c, ur, lr, bottom], 0.58)
cg.restoreGState()

NSGraphicsContext.restoreGraphicsState()

guard let data = rep.representation(using: .png, properties: [:]) else { fatalError("png") }
try! data.write(to: URL(fileURLWithPath: outPath))
print("Wrote \(outPath)")
