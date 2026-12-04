// Draws the Justin's DR app icon (a red rounded square, a white play glyph, "DR") at every size an .iconset holds.
//
//   swift desktop/scripts/make-icon.swift OUT.iconset
//   swift desktop/scripts/make-icon.swift OUT_DIR 80 130     # given pixel sizes as icon-<N>.png (the TV app's icons)
//
// Drawn from shapes at each size (not one picture scaled down), so the small sizes stay sharp: under 64 px the
// "DR" text is left out and the play glyph fills the square. Our own drawing, not DR's logo. bundle.sh runs this
// and turns the folder into AppIcon.icns with iconutil.
import AppKit

let args = CommandLine.arguments
guard args.count >= 2, args.dropFirst(2).allSatisfy({ Int($0).map { $0 > 0 } ?? false }) else {
    FileHandle.standardError.write("usage: make-icon.swift OUT.iconset | make-icon.swift OUT_DIR PX...\n".data(using: .utf8)!)
    exit(2)
}
let out = URL(fileURLWithPath: args[1])
try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

/// DR's red, a little lighter at the top
let top = NSColor(srgbRed: 0.94, green: 0.16, blue: 0.13, alpha: 1)
let bottom = NSColor(srgbRed: 0.80, green: 0.0, blue: 0.06, alpha: 1)

func draw(_ px: Int) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
        isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = NSSize(width: px, height: px)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let s = CGFloat(px) / 1024  // the drawing is laid out on Apple's 1024 grid
    let small = px < 64

    // The square: Apple's icon grid (824 of 1024, corner 185), with a soft shadow under it
    let inset: CGFloat = small ? 64 : 100
    let rect = NSRect(x: inset * s, y: inset * s, width: (1024 - 2 * inset) * s, height: (1024 - 2 * inset) * s)
    let square = NSBezierPath(roundedRect: rect, xRadius: 185 * s, yRadius: 185 * s)
    NSGraphicsContext.saveGraphicsState()
    if !small {
        let shadow = NSShadow()
        shadow.shadowColor = NSColor(white: 0, alpha: 0.35)
        shadow.shadowOffset = NSSize(width: 0, height: -12 * s)
        shadow.shadowBlurRadius = 24 * s
        shadow.set()
    }
    bottom.setFill()
    square.fill()
    NSGraphicsContext.restoreGraphicsState()
    NSGradient(starting: top, ending: bottom)!.draw(in: square, angle: -90)

    // The play glyph: a triangle with rounded corners, optically centred (moved right of its box's middle)
    let h: CGFloat = small ? 460 : 290
    let w = h * 0.9
    let cx: CGFloat = 512 + w * 0.08
    let cy: CGFloat = small ? 512 : 610
    let a = NSPoint(x: (cx - w / 2) * s, y: (cy + h / 2) * s)
    let b = NSPoint(x: (cx - w / 2) * s, y: (cy - h / 2) * s)
    let c = NSPoint(x: (cx + w / 2) * s, y: cy * s)
    let play = NSBezierPath()
    play.move(to: a)
    play.line(to: b)
    play.line(to: c)
    play.close()
    play.lineJoinStyle = .round
    play.lineWidth = 46 * s
    NSColor.white.setFill()
    NSColor.white.setStroke()
    play.fill()
    play.stroke()

    // "DR" under the glyph
    if !small {
        let font = NSFont.systemFont(ofSize: 190 * s, weight: .black)
        let text = NSAttributedString(
            string: "DR",
            attributes: [.font: font, .foregroundColor: NSColor.white, .kern: 6 * s])
        let size = text.size()
        text.draw(at: NSPoint(x: (1024 * s - size.width) / 2, y: 200 * s))
    }
    NSGraphicsContext.restoreGraphicsState()
    return rep
}

let sizes = args.dropFirst(2).compactMap { Int($0) }
if !sizes.isEmpty {
    for px in sizes {
        try draw(px).representation(using: .png, properties: [:])!.write(to: out.appendingPathComponent("icon-\(px).png"))
    }
    exit(0)
}

for (points, scale) in [(16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)] {
    let name = "icon_\(points)x\(points)" + (scale == 2 ? "@2x" : "") + ".png"
    let png = draw(points * scale).representation(using: .png, properties: [:])!
    try png.write(to: out.appendingPathComponent(name))
}
