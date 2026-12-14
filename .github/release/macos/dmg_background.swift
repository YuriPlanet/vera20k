// Draw the Retina (@1x and @2x) Finder background for the VERA20K game and
// desktop launcher macOS disk images (app.sh / launcher_dmg.sh / dmg_settings.py):
//   swift dmg_background.swift [--theme game|launcher] <logo.png> <kirov.png> <out-1x.png> <out-2x.png>
// CoreGraphics + CoreImage (software renderer) + CoreText + ImageIO only, so it
// renders identically on headless Intel and Apple Silicon runners without a
// window server or GPU.
//
// Coordinates match dmg_settings.py:
//   canvas:         660 x 388 pt (1320 x 776 px at @2x)
//   window_rect:    660 x 416 pt (+28 pt Finder titlebar)
//   icon_locations: game: (166, 212) / (494, 212); launcher: (166, 206) / (494, 206)
// The lower dock stays bright so Finder's black icon labels remain legible in
// both Light Mode and Dark Mode, and leaves clean margin at the bottom so a
// user's Path Bar or Status Bar never clips labels or triggers a scrollbar.
import CoreGraphics
import CoreImage
import CoreText
import Foundation
import ImageIO

enum Theme: String {
  case game
  case launcher
}

func usageAndExit() -> Never {
  FileHandle.standardError.write(
    Data(
      "usage: dmg_background.swift [--theme game|launcher] <logo.png> <kirov.png> <out-1x.png> <out-2x.png>\n"
        .utf8))
  exit(1)
}

func parseArgs() -> (theme: Theme, positional: [String]) {
  var theme: Theme = .game
  var positional: [String] = []
  var idx = 1
  let args = CommandLine.arguments
  while idx < args.count {
    if args[idx] == "--theme" {
      guard idx + 1 < args.count, let parsed = Theme(rawValue: args[idx + 1]) else {
        usageAndExit()
      }
      theme = parsed
      idx += 2
    } else {
      positional.append(args[idx])
      idx += 1
    }
  }
  guard positional.count == 4 else { usageAndExit() }
  return (theme, positional)
}

let (theme, positional) = parseArgs()

func loadImage(_ path: String) -> CGImage {
  guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
  else {
    FileHandle.standardError.write(Data("dmg_background.swift: cannot read \(path)\n".utf8))
    exit(1)
  }
  return image
}

let logoImage = loadImage(positional[0])
let kirovImage = loadImage(positional[1])

let space = CGColorSpace(name: CGColorSpace.sRGB)!
let ciContext = CIContext(options: [
  .useSoftwareRenderer: true,
  .workingColorSpace: space,
  .outputColorSpace: space,
])

let canvasW: CGFloat = 660
let canvasH: CGFloat = 388
let splitY: CGFloat = 112
let leftX: CGFloat = 166
let rightX: CGFloat = 494
// Finder centers the 103 pt app tile ~4 pt below Iloc.y (212 for game, 206 for launcher).
let iconVisualCenterY: CGFloat = theme == .launcher ? 210 : 216
let logoHeightPt: CGFloat = theme == .launcher ? 62 : 72
let kirovWidthPt: CGFloat = 128

func rgba(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1.0) -> CGColor {
  CGColor(srgbRed: r, green: g, blue: b, alpha: a)
}

func hex(_ value: UInt32, _ a: CGFloat = 1.0) -> CGColor {
  let r = CGFloat((value >> 16) & 0xFF) / 255.0
  let g = CGFloat((value >> 8) & 0xFF) / 255.0
  let b = CGFloat(value & 0xFF) / 255.0
  return rgba(r, g, b, a)
}

func drawLinear(
  _ ctx: CGContext, _ colors: [CGColor], _ locations: [CGFloat],
  _ start: CGPoint, _ end: CGPoint
) {
  let gradient = CGGradient(
    colorsSpace: space, colors: colors as CFArray, locations: locations)!
  ctx.drawLinearGradient(
    gradient, start: start, end: end,
    options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
}

func drawRadial(
  _ ctx: CGContext, _ colors: [CGColor], _ locations: [CGFloat],
  _ center: CGPoint, _ radius: CGFloat
) {
  let gradient = CGGradient(
    colorsSpace: space, colors: colors as CFArray, locations: locations)!
  ctx.drawRadialGradient(
    gradient, startCenter: center, startRadius: 0,
    endCenter: center, endRadius: radius, options: [])
}

// Resample an image with Lanczos filtering (and mild unsharp masking when
// upscaling for @2x) so metallic edges stay crisp on Retina displays.
func resampleImage(_ image: CGImage, targetHeightPx: CGFloat) -> CGImage {
  let factor = targetHeightPx / CGFloat(image.height)
  let input = CIImage(cgImage: image)
  guard let lanczos = CIFilter(name: "CILanczosScaleTransform") else { return image }
  lanczos.setValue(input, forKey: kCIInputImageKey)
  lanczos.setValue(factor, forKey: kCIInputScaleKey)
  lanczos.setValue(1.0, forKey: kCIInputAspectRatioKey)
  guard var output = lanczos.outputImage else { return image }
  let extent = output.extent
  if factor > 1.05, let unsharp = CIFilter(name: "CIUnsharpMask") {
    unsharp.setValue(output, forKey: kCIInputImageKey)
    unsharp.setValue(1.1, forKey: kCIInputRadiusKey)
    unsharp.setValue(0.32, forKey: kCIInputIntensityKey)
    if let sharpened = unsharp.outputImage {
      output = sharpened.cropped(to: extent)
    }
  }
  return ciContext.createCGImage(output, from: extent) ?? image
}

func render(scale: Int, outputPath: String) -> Bool {
  let pixelW = Int(canvasW) * scale
  let pixelH = Int(canvasH) * scale
  let pxScale = CGFloat(scale)
  guard let ctx = CGContext(
    data: nil, width: pixelW, height: pixelH, bitsPerComponent: 8, bytesPerRow: 0,
    space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
  else { return false }

  ctx.interpolationQuality = .high
  ctx.setAllowsAntialiasing(true)
  ctx.setShouldAntialias(true)

  ctx.saveGState()
  ctx.scaleBy(x: pxScale, y: pxScale)
  // Flip into top-left origin so layout coordinates match Finder icon locations.
  ctx.translateBy(x: 0, y: canvasH)
  ctx.scaleBy(x: 1, y: -1)

  // 1. Clean atmospheric command header:
  //    game: Soviet crimson left -> Allied cobalt right.
  //    launcher: deep orbital navy -> cosmic cobalt matching the launcher UI.
  ctx.saveGState()
  ctx.clip(to: CGRect(x: 0, y: 0, width: canvasW, height: splitY))
  switch theme {
  case .game:
    drawLinear(
      ctx, [hex(0x17090C), hex(0x10131C), hex(0x0B1526)], [0, 0.5, 1],
      CGPoint(x: 0, y: 0), CGPoint(x: canvasW, y: splitY))
    drawRadial(
      ctx, [hex(0xE53C24, 0.36), hex(0xF08C28, 0.11), hex(0xE53C24, 0.0)], [0, 0.45, 1],
      CGPoint(x: leftX - 15, y: splitY + 12), 240)
    drawRadial(
      ctx, [hex(0x2884F8, 0.32), hex(0x4AB0FF, 0.08), hex(0x2884F8, 0.0)], [0, 0.45, 1],
      CGPoint(x: rightX + 15, y: splitY + 12), 240)
    drawRadial(
      ctx, [rgba(1, 0.92, 0.85, 0.10), rgba(1, 1, 1, 0.0)], [0, 1],
      CGPoint(x: canvasW / 2, y: splitY * 0.48), 190)
  case .launcher:
    drawLinear(
      ctx, [hex(0x050C1B), hex(0x0A1B38), hex(0x071226)], [0, 0.52, 1],
      CGPoint(x: 0, y: 0), CGPoint(x: canvasW, y: splitY))
    drawRadial(
      ctx, [hex(0x1D6CE8, 0.34), hex(0x3B96FF, 0.10), hex(0x1D6CE8, 0.0)], [0, 0.45, 1],
      CGPoint(x: leftX - 15, y: splitY + 12), 245)
    drawRadial(
      ctx, [hex(0x2890FF, 0.30), hex(0x52BFFF, 0.09), hex(0x2890FF, 0.0)], [0, 0.45, 1],
      CGPoint(x: rightX + 15, y: splitY + 12), 245)
    drawRadial(
      ctx, [hex(0x70C6FF, 0.14), rgba(1, 1, 1, 0.0)], [0, 1],
      CGPoint(x: canvasW / 2, y: splitY * 0.44), 195)
  }
  drawLinear(
    ctx, [rgba(0, 0, 0, 0.24), rgba(0, 0, 0, 0.0)], [0, 1],
    CGPoint(x: 0, y: 0), CGPoint(x: 0, y: 18))

  // Command & Conquer VERA20K emblem centered and snapped to device pixels.
  // CGContext.setShadow takes device-space pixels, so scale offset and blur
  // explicitly to keep @1x and @2x shadows identical.
  let preparedLogo = resampleImage(logoImage, targetHeightPx: logoHeightPt * pxScale)
  let logoWidthPt = CGFloat(preparedLogo.width) / pxScale
  let logoX = ((canvasW - logoWidthPt) / 2.0 * pxScale).rounded() / pxScale
  let logoY: CGFloat = theme == .launcher ? 12.0 : (splitY - logoHeightPt) / 2.0 + 1.0
  ctx.saveGState()
  ctx.setShadow(
    offset: CGSize(width: 0, height: -2 * pxScale), blur: 10 * pxScale,
    color: rgba(0, 0, 0, 0.65))
  ctx.translateBy(x: logoX, y: logoY + logoHeightPt)
  ctx.scaleBy(x: 1, y: -1)
  ctx.draw(preparedLogo, in: CGRect(x: 0, y: 0, width: logoWidthPt, height: logoHeightPt))
  ctx.restoreGState()

  if theme == .launcher {
    let subFont = CTFontCreateWithName("AvenirNext-DemiBold" as CFString, 10.0, nil)
    let subAttrs: [CFString: Any] = [
      kCTFontAttributeName: subFont,
      kCTForegroundColorAttributeName: rgba(0.84, 0.93, 1.0, 0.88),
      kCTKernAttributeName: 3.4,
    ]
    let subStr = CFAttributedStringCreate(
      nil, "DESKTOP LAUNCHER" as CFString, subAttrs as CFDictionary)!
    let subLine = CTLineCreateWithAttributedString(subStr)
    let subBounds = CTLineGetBoundsWithOptions(subLine, .useGlyphPathBounds)
    let subX = (((canvasW - subBounds.width) / 2.0 - subBounds.origin.x) * pxScale).rounded()
      / pxScale
    ctx.saveGState()
    ctx.translateBy(x: subX, y: 95.5)
    ctx.scaleBy(x: 1, y: -1)
    ctx.textPosition = .zero
    CTLineDraw(subLine, ctx)
    ctx.restoreGState()
  }

  // Quiet © 2026 mark tucked into the bottom-right corner of the dark header,
  // keeping the lower install deck completely open and clear of Finder's Path Bar.
  let markFont = CTFontCreateWithName("AvenirNext-Medium" as CFString, 9.5, nil)
  let markAttrs: [CFString: Any] = [
    kCTFontAttributeName: markFont,
    kCTForegroundColorAttributeName: rgba(0.88, 0.92, 1.0, 0.42),
    kCTKernAttributeName: 0.5,
  ]
  let markStr = CFAttributedStringCreate(nil, "© 2026" as CFString, markAttrs as CFDictionary)!
  let markLine = CTLineCreateWithAttributedString(markStr)
  let markBounds = CTLineGetBoundsWithOptions(markLine, .useGlyphPathBounds)
  ctx.saveGState()
  ctx.translateBy(x: canvasW - 14.0 - markBounds.width - markBounds.origin.x, y: splitY - 11.0)
  ctx.scaleBy(x: 1, y: -1)
  ctx.textPosition = .zero
  CTLineDraw(markLine, ctx)
  ctx.restoreGState()
  ctx.restoreGState()

  // 2. Smooth frosted platinum install deck (high contrast for Finder's black labels).
  ctx.saveGState()
  ctx.clip(to: CGRect(x: 0, y: splitY, width: canvasW, height: canvasH - splitY))
  switch theme {
  case .game:
    drawLinear(
      ctx, [hex(0xF5F7FA), hex(0xE8EBF3)], [0, 1],
      CGPoint(x: 0, y: splitY), CGPoint(x: 0, y: canvasH))
    drawRadial(
      ctx, [hex(0xD63B2F, 0.09), hex(0xE8903A, 0.03), hex(0xD63B2F, 0.0)], [0, 0.45, 1],
      CGPoint(x: leftX, y: iconVisualCenterY), 205)
  case .launcher:
    drawLinear(
      ctx, [hex(0xF5F8FC), hex(0xE7EDF6)], [0, 1],
      CGPoint(x: 0, y: splitY), CGPoint(x: 0, y: canvasH))
    drawRadial(
      ctx, [hex(0x1E6AE5, 0.10), hex(0x4EA6FF, 0.03), hex(0x1E6AE5, 0.0)], [0, 0.45, 1],
      CGPoint(x: leftX, y: iconVisualCenterY), 205)
  }
  drawRadial(
    ctx, [hex(0x227DF2, 0.10), hex(0x52AAFF, 0.03), hex(0x227DF2, 0.0)], [0, 0.48, 1],
    CGPoint(x: rightX, y: iconVisualCenterY), 205)
  drawLinear(
    ctx, [rgba(0.03, 0.05, 0.10, 0.16), rgba(0.03, 0.05, 0.10, 0.0)], [0, 1],
    CGPoint(x: 0, y: splitY), CGPoint(x: 0, y: splitY + 14))
  ctx.restoreGState()

  // 3. Accent hairline separating header and install deck.
  ctx.saveGState()
  ctx.clip(to: CGRect(x: 0, y: splitY - 1.5, width: canvasW, height: 2.0))
  switch theme {
  case .game:
    drawLinear(
      ctx, [hex(0xDE3D2A, 0.92), hex(0xF2A63B, 0.85), hex(0x2684F6, 0.92)], [0, 0.5, 1],
      CGPoint(x: 0, y: splitY), CGPoint(x: canvasW, y: splitY))
  case .launcher:
    drawLinear(
      ctx, [hex(0x1E6AE5, 0.92), hex(0x62C8FF, 0.88), hex(0x2684F6, 0.92)], [0, 0.5, 1],
      CGPoint(x: 0, y: splitY), CGPoint(x: canvasW, y: splitY))
  }
  ctx.restoreGState()

  // 4. Icon station cards leaving a 156 pt corridor in the middle (252..408).
  //    The launcher card adds 12 pt vertically so "VERA20K Launcher" stays
  //    comfortably inside the card whether Finder draws it on one or two lines,
  //    while still leaving 26 pt clear above Finder's Path Bar (y = 360).
  let cardW: CGFloat = 172
  let cardH: CGFloat = theme == .launcher ? 196 : 184
  let cardTop: CGFloat = theme == .launcher ? 138 : 144

  let leftCard = CGRect(x: leftX - cardW / 2, y: cardTop, width: cardW, height: cardH)
  let leftPath = CGPath(roundedRect: leftCard, cornerWidth: 26, cornerHeight: 26, transform: nil)
  ctx.saveGState()
  ctx.setShadow(
    offset: CGSize(width: 0, height: -3 * pxScale), blur: 10 * pxScale,
    color: rgba(0.10, 0.08, 0.16, 0.09))
  ctx.addPath(leftPath)
  ctx.setFillColor(rgba(1, 1, 1, 0.80))
  ctx.fillPath()
  ctx.restoreGState()
  ctx.addPath(leftPath)
  ctx.setStrokeColor(rgba(0.12, 0.14, 0.20, 0.08))
  ctx.setLineWidth(1.0)
  ctx.strokePath()

  // Dashed Allied-blue drop target around Applications (language-neutral drop cue).
  let rightCard = CGRect(x: rightX - cardW / 2, y: cardTop, width: cardW, height: cardH)
  let rightPath = CGPath(roundedRect: rightCard, cornerWidth: 26, cornerHeight: 26, transform: nil)
  ctx.saveGState()
  ctx.addPath(rightPath)
  ctx.setFillColor(rgba(0.16, 0.50, 0.96, 0.048))
  ctx.fillPath()
  ctx.addPath(rightPath)
  ctx.setStrokeColor(rgba(0.14, 0.48, 0.93, 0.38))
  ctx.setLineWidth(1.75)
  ctx.setLineDash(phase: 0, lengths: [7, 6])
  ctx.setLineCap(.round)
  ctx.strokePath()
  ctx.restoreGState()

  // 5. Kirov airship flying left-to-right from VERA20K toward Applications,
  // centered cleanly inside the 156 pt corridor (252..408) with 14 pt margins.
  let kirovHeightPt = kirovWidthPt * CGFloat(kirovImage.height) / CGFloat(kirovImage.width)
  let preparedKirov = resampleImage(kirovImage, targetHeightPx: kirovHeightPt * pxScale)
  let drawKirovW = CGFloat(preparedKirov.width) / pxScale
  let drawKirovH = CGFloat(preparedKirov.height) / pxScale
  let kirovX = (((canvasW - drawKirovW) / 2.0) * pxScale).rounded() / pxScale
  let kirovY = ((iconVisualCenterY - drawKirovH * 0.426) * pxScale).rounded() / pxScale

  // Soft diffused ground shadow underneath the airship.
  ctx.saveGState()
  ctx.translateBy(x: kirovX + drawKirovW / 2.0, y: kirovY + drawKirovH + 9.0)
  ctx.scaleBy(x: 1.0, y: 0.20)
  drawRadial(
    ctx, [rgba(0.06, 0.08, 0.14, 0.17), rgba(0.06, 0.08, 0.14, 0.0)], [0, 1],
    .zero, drawKirovW * 0.44)
  ctx.restoreGState()

  // Draw the Kirov airship right-side up with subtle lift shadow.
  ctx.saveGState()
  ctx.setShadow(
    offset: CGSize(width: 0, height: -2 * pxScale), blur: 6 * pxScale,
    color: rgba(0.05, 0.06, 0.12, 0.20))
  ctx.translateBy(x: kirovX, y: kirovY + drawKirovH)
  ctx.scaleBy(x: 1, y: -1)
  ctx.draw(preparedKirov, in: CGRect(x: 0, y: 0, width: drawKirovW, height: drawKirovH))
  ctx.restoreGState()

  ctx.restoreGState()

  guard let image = ctx.makeImage(),
    let output = CGImageDestinationCreateWithURL(
      URL(fileURLWithPath: outputPath) as CFURL, "public.png" as CFString, 1, nil)
  else { return false }
  CGImageDestinationAddImage(output, image, nil)
  return CGImageDestinationFinalize(output)
}

guard render(scale: 1, outputPath: positional[2]),
  render(scale: 2, outputPath: positional[3])
else {
  FileHandle.standardError.write(Data("dmg_background.swift: failed to write PNG output\n".utf8))
  exit(1)
}
