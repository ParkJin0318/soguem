#!/usr/bin/env swift
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let canvas = 1024
let scale: CGFloat = 19
let originX: CGFloat = 512 - 24 * scale
let originY: CGFloat = 28
let eyeScale: CGFloat = 1.12
let eyeOverlap: CGFloat = 3

func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
    CGPoint(x: originX + x * scale, y: originY + y * scale)
}

func body() -> CGPath {
    let path = CGMutablePath()
    path.move(to: point(24, 9.6))
    path.addCurve(to: point(42.3, 28.2), control1: point(34.2, 9.6), control2: point(41.4, 18.4))
    path.addCurve(to: point(24, 40.4), control1: point(43, 35.6), control2: point(36.8, 40.4))
    path.addCurve(to: point(5.7, 28.2), control1: point(11.2, 40.4), control2: point(5, 35.6))
    path.addCurve(to: point(24, 9.6), control1: point(6.6, 18.4), control2: point(13.8, 9.6))
    path.closeSubpath()
    return path
}

func eyes(grow: CGFloat = 0) -> CGPath {
    let path = CGMutablePath()
    for cx in [18.4, 29.6] as [CGFloat] {
        let center = point(cx, 26)
        let rx = 2.6 * scale * eyeScale + grow
        let ry = 3.4 * scale * eyeScale + grow
        path.addEllipse(in: CGRect(x: center.x - rx, y: center.y - ry, width: rx * 2, height: ry * 2))
    }
    return path
}

func write(_ name: String, to folder: URL, draw: (CGContext) -> Void) throws {
    guard let context = CGContext(
        data: nil, width: canvas, height: canvas, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else { throw CocoaError(.fileWriteUnknown) }
    context.translateBy(x: 0, y: CGFloat(canvas))
    context.scaleBy(x: 1, y: -1)
    context.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    draw(context)
    let url = folder.appendingPathComponent(name)
    guard let image = context.makeImage(),
          let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
    else { throw CocoaError(.fileWriteUnknown) }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else { throw CocoaError(.fileWriteUnknown) }
    print("▸ \(url.path)")
}

let folder = CommandLine.arguments.count > 1
    ? URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
    : URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../rust/crates/soguem-shell/resources/AppIcon.icon/Assets").standardizedFileURL
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)

try write("body.png", to: folder) { context in
    context.addPath(body())
    context.addPath(eyes())
    context.fillPath(using: .evenOdd)
}
try write("eyes.png", to: folder) { context in
    context.addPath(eyes(grow: eyeOverlap))
    context.fillPath()
}
