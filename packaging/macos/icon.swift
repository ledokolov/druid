// Рисует значок Druid 1024×1024: почти чёрный скруглённый квадрат, белая буква D одной линией
// и светящаяся точка внутри. Запуск: swift icon.swift out.png
import AppKit

let size: CGFloat = 1024
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon.png"
let space = CGColorSpaceCreateDeviceRGB()
guard let ctx = CGContext(data: nil, width: Int(size), height: Int(size), bitsPerComponent: 8, bytesPerRow: 0,
                          space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { exit(1) }

func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor { CGColor(red: r / 255, green: g / 255, blue: b / 255, alpha: a) }

// Фон: квадрат со скруглением как у значков macOS (поле 100 px) и мягкой тенью.
let rect = CGRect(x: 100, y: 100, width: 824, height: 824)
let bg = CGPath(roundedRect: rect, cornerWidth: 186, cornerHeight: 186, transform: nil)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -14), blur: 30, color: rgb(0, 0, 0, 0.38))
ctx.addPath(bg); ctx.setFillColor(rgb(11, 11, 16)); ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(bg); ctx.clip()
let grad = CGGradient(colorsSpace: space, colors: [rgb(26, 27, 36), rgb(8, 8, 12)] as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(grad, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])
// Едва заметное фиолетовое свечение за буквой.
let haze = CGGradient(colorsSpace: space, colors: [rgb(124, 132, 255, 0.16), rgb(124, 132, 255, 0)] as CFArray, locations: [0, 1])!
ctx.drawRadialGradient(haze, startCenter: CGPoint(x: 512, y: 470), startRadius: 0, endCenter: CGPoint(x: 512, y: 470), endRadius: 420, options: [])
ctx.restoreGState()

// Тонкий светлый кант по краю — значок не сливается с тёмным Dock.
ctx.saveGState()
ctx.addPath(CGPath(roundedRect: rect.insetBy(dx: 2, dy: 2), cornerWidth: 184, cornerHeight: 184, transform: nil))
ctx.setStrokeColor(rgb(255, 255, 255, 0.09)); ctx.setLineWidth(4); ctx.strokePath()
ctx.restoreGState()

// Буква D одной линией: прямая слева и полукруг справа, концы скруглены.
let stroke: CGFloat = 54
let top: CGFloat = 724, bottom: CGFloat = 300
let r = (top - bottom) / 2
let stemX: CGFloat = 356
let arcX = stemX + 100                  // центр дуги
let d = CGMutablePath()
d.move(to: CGPoint(x: stemX, y: bottom))
d.addLine(to: CGPoint(x: stemX, y: top))
d.addLine(to: CGPoint(x: arcX, y: top))
d.addArc(center: CGPoint(x: arcX, y: (top + bottom) / 2), radius: r, startAngle: .pi / 2, endAngle: -.pi / 2, clockwise: true)
d.closeSubpath()
ctx.saveGState()
ctx.setShadow(offset: .zero, blur: 18, color: rgb(255, 255, 255, 0.18))
ctx.addPath(d)
ctx.setStrokeColor(rgb(250, 250, 255)); ctx.setLineWidth(stroke); ctx.setLineCap(.round); ctx.setLineJoin(.round)
ctx.strokePath()
ctx.restoreGState()

// Светящаяся точка внутри буквы.
let dot = CGPoint(x: arcX + 20, y: 512)
let glow = CGGradient(colorsSpace: space, colors: [rgb(139, 147, 255, 0.55), rgb(139, 147, 255, 0)] as CFArray, locations: [0, 1])!
ctx.drawRadialGradient(glow, startCenter: dot, startRadius: 0, endCenter: dot, endRadius: 110, options: [])
let dotGrad = CGGradient(colorsSpace: space, colors: [rgb(196, 200, 255), rgb(124, 132, 255)] as CFArray, locations: [0, 1])!
ctx.saveGState()
ctx.addEllipse(in: CGRect(x: dot.x - 34, y: dot.y - 34, width: 68, height: 68)); ctx.clip()
ctx.drawRadialGradient(dotGrad, startCenter: CGPoint(x: dot.x - 10, y: dot.y + 10), startRadius: 0, endCenter: dot, endRadius: 40, options: [])
ctx.restoreGState()

guard let image = ctx.makeImage(),
      let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]) else { exit(1) }
try png.write(to: URL(fileURLWithPath: out))
