// Draws the app icon: a key riding a wave. Usage: swift scripts/icon.swift <out.iconset>
import AppKit

let out = URL(filePath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

func draw(_ size: CGFloat, in c: CGContext) {
    c.scaleBy(x: size / 1024, y: size / 1024)
    let tile = CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 186, cornerHeight: 186, transform: nil)
    c.addPath(tile)
    c.clip()
    c.setFillColor(CGColor(srgbRed: 0.792, green: 0.122, blue: 0.498, alpha: 1))
    c.fill(CGRect(x: 0, y: 0, width: 1024, height: 1024))

    // Water: one swell, darker than the tile, crossing the key's shadow side.
    let water = CGMutablePath()
    water.move(to: CGPoint(x: 100, y: 372))
    water.addCurve(to: CGPoint(x: 512, y: 372), control1: CGPoint(x: 230, y: 470), control2: CGPoint(x: 370, y: 470))
    water.addCurve(to: CGPoint(x: 924, y: 372), control1: CGPoint(x: 654, y: 274), control2: CGPoint(x: 794, y: 274))
    water.addLine(to: CGPoint(x: 924, y: 100))
    water.addLine(to: CGPoint(x: 100, y: 100))
    c.addPath(water)
    c.setFillColor(CGColor(srgbRed: 0.42, green: 0.02, blue: 0.25, alpha: 1))
    c.fillPath()

    c.translateBy(x: 512, y: 540)
    c.rotate(by: -0.21)
    c.setFillColor(.white)
    let key = CGMutablePath()
    key.addEllipse(in: CGRect(x: -316, y: -128, width: 256, height: 256))
    key.addEllipse(in: CGRect(x: -248, y: -60, width: 120, height: 120))
    c.addPath(key)
    c.fillPath(using: .evenOdd)
    c.addPath(CGPath(roundedRect: CGRect(x: -84, y: -36, width: 400, height: 72), cornerWidth: 20, cornerHeight: 20, transform: nil))
    c.addPath(CGPath(roundedRect: CGRect(x: 152, y: -128, width: 64, height: 130), cornerWidth: 16, cornerHeight: 16, transform: nil))
    c.addPath(CGPath(roundedRect: CGRect(x: 252, y: -106, width: 64, height: 110), cornerWidth: 16, cornerHeight: 16, transform: nil))
    c.fillPath()
}

for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let pixels = points * scale
        let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        draw(CGFloat(pixels), in: context)
        let png = NSBitmapImageRep(cgImage: context.makeImage()!).representation(using: .png, properties: [:])!
        try png.write(to: out.appending(path: "icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"))
    }
}
