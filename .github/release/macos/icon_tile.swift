// Put Red Alert 2's red star (../icon.png) on a Midnight Cobalt tile that fills
// macOS's icon grid, 824 px with 185 px corners on a 1024 px canvas, so macOS
// shows it as a standard app icon instead of on its grey stand-in tile (app.sh):
//   swift icon_tile.swift <star.png> <out.png>
// CoreGraphics only, so it draws without a window server.
import CoreGraphics
import Foundation
import ImageIO

let args = CommandLine.arguments
guard args.count == 3 else {
  FileHandle.standardError.write(Data("usage: icon_tile.swift <star.png> <out.png>\n".utf8))
  exit(1)
}
guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: args[1]) as CFURL, nil),
  let star = CGImageSourceCreateImageAtIndex(source, 0, nil)
else {
  FileHandle.standardError.write(Data("icon_tile.swift: cannot read \(args[1])\n".utf8))
  exit(1)
}

let space = CGColorSpace(name: CGColorSpace.sRGB)!
func hex(_ value: UInt32, _ alpha: CGFloat = 1.0) -> CGColor {
  CGColor(
    srgbRed: CGFloat((value >> 16) & 0xFF) / 255.0,
    green: CGFloat((value >> 8) & 0xFF) / 255.0,
    blue: CGFloat(value & 0xFF) / 255.0,
    alpha: alpha)
}

let context = CGContext(
  data: nil, width: 1024, height: 1024, bitsPerComponent: 8, bytesPerRow: 0, space: space,
  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
context.interpolationQuality = .high
context.setAllowsAntialiasing(true)
context.setShouldAntialias(true)

let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
context.addPath(CGPath(roundedRect: tile, cornerWidth: 185, cornerHeight: 185, transform: nil))
context.clip()

// Midnight Cobalt gradient, lighter at the top (the y axis points up).
let shade = CGGradient(
  colorsSpace: space,
  colors: [hex(0x060C18), hex(0x0E1D38), hex(0x18315A)] as CFArray,
  locations: [0, 0.58, 1])!
context.drawLinearGradient(
  shade, start: CGPoint(x: 512, y: tile.minY), end: CGPoint(x: 512, y: tile.maxY), options: [])

// Cool cobalt upper sheen and a subtle warm ember glow behind the star.
let sheen = CGGradient(
  colorsSpace: space,
  colors: [hex(0x3B8CFF, 0.26), hex(0x3B8CFF, 0)] as CFArray,
  locations: [0, 1])!
context.drawRadialGradient(
  sheen, startCenter: CGPoint(x: 512, y: tile.maxY - 60), startRadius: 0,
  endCenter: CGPoint(x: 512, y: tile.maxY - 60), endRadius: 540, options: [])

let glow = CGGradient(
  colorsSpace: space,
  colors: [hex(0xFF8C24, 0.22), hex(0xFF3C1A, 0.06), hex(0xFF3C1A, 0)] as CFArray,
  locations: [0, 0.55, 1])!
context.drawRadialGradient(
  glow, startCenter: CGPoint(x: 512, y: 500), startRadius: 0,
  endCenter: CGPoint(x: 512, y: 500), endRadius: 390, options: [])

// Ground the star on the cobalt tile with a soft drop shadow.
context.saveGState()
context.setShadow(
  offset: CGSize(width: 0, height: -20), blur: 42,
  color: CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 0.65))
context.draw(star, in: tile.insetBy(dx: 62, dy: 62))
context.restoreGState()

// Subtle cool-blue inner glass rim.
context.addPath(
  CGPath(roundedRect: tile.insetBy(dx: 4, dy: 4), cornerWidth: 181, cornerHeight: 181, transform: nil))
context.setStrokeColor(CGColor(srgbRed: 0.65, green: 0.82, blue: 1.0, alpha: 0.22))
context.setLineWidth(8)
context.strokePath()

guard let image = context.makeImage(),
  let output = CGImageDestinationCreateWithURL(
    URL(fileURLWithPath: args[2]) as CFURL, "public.png" as CFString, 1, nil)
else { exit(1) }
CGImageDestinationAddImage(output, image, nil)
guard CGImageDestinationFinalize(output) else { exit(1) }
