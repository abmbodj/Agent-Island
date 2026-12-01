// Renders the sprite's real layers offscreen at chosen media times, as contact sheets for motion review.
// Run: swiftc -parse-as-library macos/AgentIsland/{Sprite,IslandMotion,Theme}.swift macos/Tests/SpriteFrames.swift -o /tmp/sprite-frames && /tmp/sprite-frames <out-dir>
import AppKit
import Metal
import QuartzCore

@main
struct SpriteFrames {
    static let size = CGSize(width: 640, height: 200)
    static let notch = CGSize(width: 185, height: 32)
    static var mid: CGFloat { size.width / 2 }
    static var top: CGFloat { size.height }

    static func pocketShape(pocket: CGFloat, right: CGFloat) -> (IslandShape, CGPoint) {
        let l = mid - notch.width / 2 - pocket, r = mid + notch.width / 2 + right
        return (IslandShape(left: l, right: r, bottom: top - notch.height, radius: 10, shoulder: 6, top: top),
                CGPoint(x: l + pocket / 2, y: top - notch.height / 2))
    }
    static func openShape(width: CGFloat, height: CGFloat) -> (IslandShape, CGPoint) {
        let l = mid - width / 2
        return (IslandShape(left: l, right: mid + width / 2, bottom: top - height, radius: 20, shoulder: 6, top: top),
                CGPoint(x: l + 22, y: top - notch.height / 2))
    }

    final class Stage {
        let root = CALayer(), fill = CAShapeLayer(), clip = CALayer(), mask = CAShapeLayer(), contentMask = CAShapeLayer()
        let notchLayer = CALayer(), sprite = Sprite(), holder = CALayer()
        lazy var motion = IslandMotion(fill: fill, masks: [contentMask, mask])
        let texture: MTLTexture, renderer: CARenderer
        /// The renderer is attached before anything animates: CA drops animations committed on a detached tree.
        init(crop: CGRect, scale: CGFloat) {
            let w = Int(crop.width * scale), h = Int(crop.height * scale)
            let desc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: w, height: h, mipmapped: false)
            desc.usage = [.renderTarget, .shaderRead]
            desc.storageMode = .shared
            texture = device.makeTexture(descriptor: desc)!
            holder.bounds = CGRect(x: 0, y: 0, width: w, height: h)
            renderer = CARenderer(mtlTexture: texture, options: nil)
            renderer.layer = holder
            renderer.bounds = holder.bounds
            root.transform = CATransform3DConcat(CATransform3DMakeTranslation(-crop.minX, -crop.minY, 0), CATransform3DMakeScale(scale, scale, 1))
            root.bounds = CGRect(origin: .zero, size: size)
            root.anchorPoint = .zero
            holder.anchorPoint = .zero
            holder.addSublayer(root)
            root.backgroundColor = NSColor(srgbRed: 0.55, green: 0.57, blue: 0.62, alpha: 1).cgColor
            fill.fillColor = NSColor.black.cgColor
            clip.frame = root.bounds
            mask.frame = root.bounds
            clip.mask = mask
            notchLayer.backgroundColor = NSColor.black.cgColor
            notchLayer.frame = CGRect(x: mid - notch.width / 2, y: top - notch.height, width: notch.width, height: notch.height)
            notchLayer.cornerRadius = 8
            notchLayer.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner]
            root.addSublayer(fill)
            root.addSublayer(clip)
            clip.addSublayer(sprite.layer)
            root.addSublayer(notchLayer)
        }
        func go(_ s: (IslandShape, CGPoint), animated: Bool = true) {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            motion.set(s.0, in: size, animated: animated)
            sprite.place(s.1, animated: animated)
            CATransaction.commit()
        }
    }

    static let device = MTLCreateSystemDefaultDevice()!

    static func render(_ stage: Stage, at time: CFTimeInterval) -> CGImage {
        let w = stage.texture.width, h = stage.texture.height
        CATransaction.flush()
        stage.renderer.beginFrame(atTime: time, timeStamp: nil)
        stage.renderer.addUpdate(stage.renderer.bounds)
        stage.renderer.render()
        stage.renderer.endFrame()
        usleep(30_000)
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        stage.texture.getBytes(&bytes, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue),
                       provider: CGDataProvider(data: Data(bytes) as CFData)!, decode: nil, shouldInterpolate: false, intent: .defaultIntent)!
    }

    /// Frames laid out in rows, each labelled with its time.
    static func sheet(_ frames: [(String, CGImage)], columns: Int, to path: String) {
        let fw = frames[0].1.width, fh = frames[0].1.height, label = 22, gap = 6
        let rows = (frames.count + columns - 1) / columns
        let W = columns * (fw + gap) + gap, H = rows * (fh + label + gap) + gap
        let ctx = CGContext(data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: 0,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.setFillColor(gray: 0.95, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
        let ns = NSGraphicsContext(cgContext: ctx, flipped: false)
        NSGraphicsContext.current = ns
        for (i, (name, img)) in frames.enumerated() {
            let x = gap + (i % columns) * (fw + gap), y = H - (i / columns + 1) * (fh + label + gap)
            // Metal textures start at the top row; flip back to AppKit's y-up.
            ctx.saveGState()
            ctx.translateBy(x: 0, y: CGFloat(y + fh) + CGFloat(y))
            ctx.scaleBy(x: 1, y: -1)
            ctx.draw(img, in: CGRect(x: x, y: y, width: fw, height: fh))
            ctx.restoreGState()
            (name as NSString).draw(at: CGPoint(x: x + 2, y: y + fh + 4), withAttributes: [.font: NSFont.systemFont(ofSize: 14), .foregroundColor: NSColor.darkGray])
        }
        let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
        print(path)
    }

    static func timeline(_ name: String, dir: String, crop: CGRect, scale: CGFloat, times: [Double], columns: Int,
                         setup: (Stage) -> Void, action: (Stage) -> Void, during: [(Double, (Stage) -> Void)] = []) {
        let stage = Stage(crop: crop, scale: scale)
        setup(stage)
        _ = render(stage, at: CACurrentMediaTime())
        let t0 = CACurrentMediaTime() + 0.05
        // Fire each action just before its frame time: a frame stamped before an animation's begin shows model values.
        while CACurrentMediaTime() < t0 - 0.005 { usleep(500) }
        action(stage)
        var pending = during
        var frames: [(String, CGImage)] = []
        for t in times {
            while let next = pending.first, next.0 <= t {
                while CACurrentMediaTime() < t0 + next.0 - 0.005 { usleep(500) }
                next.1(stage)
                pending.removeFirst()
            }
            frames.append((String(format: "%.2fs", t), render(stage, at: t0 + t)))
        }
        sheet(frames, columns: columns, to: "\(dir)/\(name).png")
    }

    static func main() {
        let dir = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "/tmp"
        let collapsed = CGRect(x: mid - 170, y: top - 44, width: 340, height: 44)
        let open = CGRect(x: mid - 240, y: top - 120, width: 480, height: 120)

        // Poses at 8x, and at real size for the 32px silhouette check.
        do {
            var frames: [(String, CGImage)] = []
            let moods: [(String, SpriteMood)] = [("resting", .resting), ("working", .working), ("asking", .asking),
                                                 ("concerned", .concerned), ("composing", .composing)]
            let seat = pocketShape(pocket: 28, right: 40).1
            for (name, mood) in moods {
                let stage = Stage(crop: CGRect(x: seat.x - 18, y: seat.y - 16, width: 36, height: 32), scale: 8)
                stage.go(pocketShape(pocket: 28, right: 40), animated: false)
                stage.sprite.setPose(mood.pose(open: false), animated: false)
                frames.append((name, render(stage, at: CACurrentMediaTime() + 1)))
            }
            sheet(frames, columns: 5, to: "\(dir)/poses.png")
            frames = []
            for scale in [1.0, 2.0] {
                let stage = Stage(crop: collapsed, scale: scale)
                stage.go(pocketShape(pocket: 28, right: 40), animated: false)
                stage.sprite.setPose(SpriteMood.resting.pose(open: false), animated: false)
                frames.append(("\(Int(scale))x", render(stage, at: CACurrentMediaTime() + 1)))
            }
            sheet(frames, columns: 1, to: "\(dir)/actual-size.png")
        }

        let quick = stride(from: 0.0, through: 0.9, by: 1.0 / 20).map { $0 }
        timeline("expand", dir: dir, crop: open, scale: 1.5, times: quick, columns: 4,
                 setup: { $0.go(pocketShape(pocket: 28, right: 40), animated: false) },
                 action: { $0.go(openShape(width: 440, height: 300)) })
        let seat = pocketShape(pocket: 28, right: 40).1
        timeline("expand-closeup", dir: dir, crop: CGRect(x: seat.x - 70, y: seat.y - 20, width: 100, height: 36), scale: 5, times: quick, columns: 4,
                 setup: { $0.go(pocketShape(pocket: 28, right: 40), animated: false) },
                 action: { $0.go(openShape(width: 440, height: 300)) })
        timeline("collapse", dir: dir, crop: open, scale: 1.5, times: quick, columns: 4,
                 setup: { $0.go(openShape(width: 440, height: 300), animated: false) },
                 action: { $0.go(pocketShape(pocket: 28, right: 40)) })
        timeline("reversal", dir: dir, crop: open, scale: 1.5, times: quick, columns: 4,
                 setup: { $0.go(pocketShape(pocket: 28, right: 40), animated: false) },
                 action: { $0.go(openShape(width: 440, height: 300)) },
                 during: [(0.15, { $0.go(pocketShape(pocket: 28, right: 40)) })])
        timeline("asking", dir: dir, crop: collapsed, scale: 3, times: stride(from: 0.0, through: 0.6, by: 0.05).map { $0 }, columns: 6,
                 setup: { $0.go(pocketShape(pocket: 28, right: 40), animated: false); $0.sprite.setPose(SpriteMood.working.pose(open: false), animated: false) },
                 action: { $0.sprite.setPose(SpriteMood.asking.pose(open: false), animated: true) })
    }
}
