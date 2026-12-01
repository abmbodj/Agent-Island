import AppKit
import QuartzCore

/// What the island knows that the sprite may show. Built from reported session state only.
struct SpriteSignals: Equatable {
    var attention = 0
    var error = false
    var working = false
    var composing = false
}

/// The sprite's standing attitude, strongest first, so simultaneous events never fight:
/// a request outranks an error, the composer outranks background work.
enum SpriteMood: Equatable {
    case asking, concerned, composing, working, resting

    init(_ s: SpriteSignals) {
        if s.attention > 0 { self = .asking }
        else if s.error { self = .concerned }
        else if s.composing { self = .composing }
        else if s.working { self = .working }
        else { self = .resting }
    }

    /// Collapsed, what's worth watching sits to its right (the amber count, the session dots).
    /// Open, it's below, in the panel.
    func pose(open: Bool) -> SpritePose {
        switch self {
        case .asking: return SpritePose(gaze: open ? CGVector(dx: 0.5, dy: -1) : CGVector(dx: 1, dy: -0.1), lidL: 0, lidR: 0, reach: true)
        case .concerned: return SpritePose(gaze: CGVector(dx: -0.4, dy: -0.8), lidL: 0.34, lidR: 0.22, worry: 0.38, sink: 1)
        case .composing: return SpritePose(gaze: CGVector(dx: 0.7, dy: -1), lidL: 0.1, lidR: 0.1)
        case .working: return SpritePose(gaze: open ? CGVector(dx: 0.6, dy: -0.9) : CGVector(dx: 1, dy: -0.3), lidL: 0.16, lidR: 0.12)
        case .resting: return SpritePose(gaze: CGVector(dx: 0.15, dy: 0.05), lidL: 0.3, lidR: 0.36)
        }
    }
}

struct SpritePose: Equatable {
    /// Pupil direction, each axis -1...1.
    var gaze = CGVector.zero
    /// Upper lids, 0 open to 1 shut.
    var lidL: CGFloat = 0, lidR: CGFloat = 0
    /// Lids tilted with their inner corners raised, in radians: worry.
    var worry: CGFloat = 0
    /// How far the body settles down, in points.
    var sink: CGFloat = 0
    /// One arm raised: "over here".
    var reach = false
}

/// One-shot reactions.
enum SpriteBeat: Equatable {
    case blink
}

/// The seat follows the island with the island's own critically damped motion, so the sprite rides
/// the edge it sits on. Its body hangs behind on an underdamped spring: that lag is where the stretch,
/// the landing squash and the settle come from. Sampled once per retarget; Core Animation plays it.
struct SpriteTravel {
    struct State {
        var p: CGPoint, v = CGVector.zero, o = CGVector.zero, ov = CGVector.zero
    }
    static let step = 1.0 / 60, span = 0.9
    private static let bodyOmega = 30.0, bodyDamping = 0.36, inertia = 0.05

    private(set) var target: CGPoint
    private(set) var frames: [State]
    private var began = 0.0

    init(at seat: CGPoint) {
        target = seat
        frames = [State(p: seat)]
    }

    func state(at time: Double) -> State {
        let i = Int(((time - began) / Self.step).rounded(.down))
        return frames[min(max(0, i), frames.count - 1)]
    }

    /// The anchor starts toward the new seat after `delay`; position and velocity carry over.
    @discardableResult
    mutating func retarget(_ seat: CGPoint, at time: Double, delay: Double = 0) -> Bool {
        guard seat != target else { return false }
        var s = state(at: time)
        let from = target
        target = seat
        began = time
        frames = []
        let w = IslandTrajectory.omega, wb = Self.bodyOmega, sub = 4, h = Self.step / Double(sub)
        let n = Int(((Self.span + delay) / Self.step).rounded(.up))
        for k in 0...n {
            frames.append(s)
            for j in 0..<sub {
                let goal = Double(k) * Self.step + Double(j) * h < delay ? from : seat
                let ax = w * w * (goal.x - s.p.x) - 2 * w * s.v.dx
                let ay = w * w * (goal.y - s.p.y) - 2 * w * s.v.dy
                s.v.dx += ax * h; s.v.dy += ay * h
                s.p.x += s.v.dx * h; s.p.y += s.v.dy * h
                s.ov.dx += (-wb * wb * s.o.dx - 2 * Self.bodyDamping * wb * s.ov.dx - Self.inertia * ax) * h
                s.ov.dy += (-wb * wb * s.o.dy - 2 * Self.bodyDamping * wb * s.ov.dy - Self.inertia * ay) * h
                s.o.dx += s.ov.dx * h; s.o.dy += s.ov.dy * h
            }
        }
        frames[n] = State(p: seat)
        return true
    }

    /// Squash and stretch along the body's velocity (area kept), a lean against travel, and the lag.
    static func bodyTransform(_ s: State) -> CATransform3D {
        let u = CGVector(dx: s.v.dx + s.ov.dx, dy: s.v.dy + s.ov.dy)
        let speed = hypot(u.dx, u.dy)
        let stretch = 1 + 0.2 * tanh(speed / 700)
        let angle = atan2(u.dy, u.dx)
        let lean = max(-0.3, min(0.3, u.dx * 0.00028))
        let limit: CGFloat = 3.5
        var t = CATransform3DMakeRotation(lean, 0, 0, 1)
        t = CATransform3DConcat(t, CATransform3DMakeRotation(-angle, 0, 0, 1))
        t = CATransform3DConcat(t, CATransform3DMakeScale(stretch, 1 / stretch, 1))
        t = CATransform3DConcat(t, CATransform3DMakeRotation(angle, 0, 0, 1))
        return CATransform3DConcat(t, CATransform3DMakeTranslation(limit * tanh(s.o.dx / limit), limit * tanh(s.o.dy / limit), 0))
    }
}

/// A soot sprite drawn as layers: fuzzy body, two mismatched eyes with lids, wire arms.
/// Everything moves in Core Animation; between events nothing runs.
final class Sprite {
    /// Positioned at the seat. Bounds are the sprite's own 28pt canvas, body centered.
    let layer = CALayer()
    /// One-shot reactions and the resting sink, anchored at the feet so squash stays grounded.
    private let beat = CALayer()
    /// Travel lag, stretch and lean.
    private let body = CALayer()
    private let fuzz = CAShapeLayer()
    /// The eyes together, turning toward where the body is going.
    private let face = CALayer()
    private let eyes: [Eye]
    private let arms = [CAShapeLayer(), CAShapeLayer()]
    private var travel: SpriteTravel?
    private(set) var pose = SpritePose()

    static let canvas: CGFloat = 28
    private static let radius: CGFloat = 7.4
    /// oklch(0.31 0.008 70): charcoal that still reads on notch black.
    static let charcoal = NSColor(srgbRed: 0.170, green: 0.158, blue: 0.145, alpha: 1)
    /// oklch(0.19 0.006 70)
    static let pupil = NSColor(srgbRed: 0.075, green: 0.069, blue: 0.063, alpha: 1)
    private static let fuzzFrames = (0..<3).map { fuzzPath(variant: $0) }

    init() {
        let c = Self.canvas
        eyes = [Eye(center: CGPoint(x: c / 2 - 2.9, y: c / 2 + 0.9), size: CGSize(width: 5.0, height: 5.8), pupil: 1.3),
                Eye(center: CGPoint(x: c / 2 + 3.0, y: c / 2 + 1.3), size: CGSize(width: 4.5, height: 5.2), pupil: 1.2)]
        layer.bounds = CGRect(x: 0, y: 0, width: c, height: c)
        let feet = (c / 2 - Self.radius) / c
        beat.bounds = layer.bounds
        beat.anchorPoint = CGPoint(x: 0.5, y: feet)
        beat.position = CGPoint(x: c / 2, y: c * feet)
        body.bounds = layer.bounds
        body.position = CGPoint(x: c / 2, y: c / 2)
        fuzz.frame = layer.bounds
        fuzz.anchorPoint = CGPoint(x: 0.5, y: feet)
        fuzz.position = CGPoint(x: c / 2, y: c * feet)
        fuzz.path = Self.fuzzFrames[0]
        fuzz.fillColor = Self.charcoal.cgColor
        face.frame = layer.bounds
        for (i, arm) in arms.enumerated() {
            arm.frame = layer.bounds
            arm.path = Self.armPath(right: i == 1)
            arm.strokeColor = Theme.muted.withAlphaComponent(0.85).cgColor
            arm.fillColor = nil
            arm.lineWidth = 0.9
            arm.lineCap = .round
            arm.strokeEnd = 0
        }
        layer.addSublayer(beat)
        beat.addSublayer(body)
        arms.forEach(body.addSublayer)
        body.addSublayer(fuzz)
        body.addSublayer(face)
        eyes.forEach { face.addSublayer($0.blinker) }
        apply(pose, duration: 0)
    }

    // MARK: Travel

    func place(_ seat: CGPoint, animated: Bool) {
        let now = CACurrentMediaTime()
        guard var travel, animated, !Theme.reduceMotion else {
            self.travel = SpriteTravel(at: seat)
            for (l, k) in [(layer, "travel"), (body, "travel"), (face, "travel"), (fuzz, "boil")] { l.removeAnimation(forKey: k) }
            layer.position = seat
            body.transform = CATransform3DIdentity
            face.position = CGPoint(x: Self.canvas / 2, y: Self.canvas / 2)
            return
        }
        guard travel.retarget(seat, at: now) else { return }
        self.travel = travel
        let frames = travel.frames
        let duration = Double(frames.count - 1) * SpriteTravel.step
        layer.position = seat
        body.transform = CATransform3DIdentity
        let mid = Self.canvas / 2
        face.position = CGPoint(x: mid, y: mid)
        add(layer, "position", frames.map { NSValue(point: $0.p) }, duration, at: now, key: "travel")
        add(body, "transform", frames.map { NSValue(caTransform3D: SpriteTravel.bodyTransform($0)) }, duration, at: now, key: "travel")
        // The eyes look where the body is about to go, a few frames ahead of it.
        let lead = 4
        add(face, "position", frames.indices.map { i in
            let v = frames[min(frames.count - 1, i + lead)].v
            let speed = hypot(v.dx, v.dy)
            let k = speed > 1 ? min(1, speed / 250) * 1.1 / speed : 0
            return NSValue(point: CGPoint(x: mid + v.dx * k, y: mid + v.dy * k * 0.6))
        }, duration, at: now, key: "travel")
        // Fuzz boils on twos while it moves, like a hand-drawn line, then holds still.
        let boil = frames.indices.map { i -> CGPath in
            let s = frames[i]
            return hypot(s.v.dx + s.ov.dx, s.v.dy + s.ov.dy) > 30 ? Self.fuzzFrames[(i / 5) % 3] : Self.fuzzFrames[0]
        }
        let a = CAKeyframeAnimation(keyPath: "path")
        a.values = boil
        a.calculationMode = .discrete
        a.beginTime = now
        a.duration = duration
        fuzz.add(a, forKey: "boil")
    }

    // MARK: Pose

    func setPose(_ p: SpritePose, animated: Bool) {
        guard p != pose else { return }
        pose = p
        apply(p, duration: animated ? (Theme.reduceMotion ? Motion.reducedDuration : Motion.detailDuration) : 0)
        if animated { play(.blink, delay: 0.12) }
    }

    private func apply(_ p: SpritePose, duration: Double) {
        for (i, (eye, lid)) in zip(eyes, [p.lidL, p.lidR]).enumerated() {
            animate(eye.lid, "position", to: NSValue(point: eye.lidPosition(lid)), duration, key: "pose")
            animate(eye.lid, "transform.rotation.z", to: (i == 0 ? 1 : -1) * p.worry, duration, key: "pose.worry")
            // Saccades are quick; lids follow at the pose's pace.
            animate(eye.pupil, "position", to: NSValue(point: eye.pupilPosition(p.gaze)), min(duration, 0.09), key: "pose")
        }
        animate(beat, "transform", to: NSValue(caTransform3D: CATransform3DMakeTranslation(0, -p.sink, 0)), duration, key: "pose")
        animate(arms[1], "strokeEnd", to: p.reach ? 1 : 0, duration * 1.4, key: "pose")
    }

    // MARK: Beats

    func play(_ beat: SpriteBeat, delay: Double = 0) {
        let now = CACurrentMediaTime() + delay
        switch beat {
        case .blink:
            for (i, eye) in eyes.enumerated() {
                let a = CAKeyframeAnimation(keyPath: "transform.scale.y")
                a.values = [1, 0.08, 1]
                a.keyTimes = [0, 0.4, 1]
                a.duration = 0.17
                a.beginTime = now + Double(i) * 0.025
                eye.blinker.add(a, forKey: "blink")
            }
        }
    }

    // MARK: Helpers

    private func add(_ layer: CALayer, _ keyPath: String, _ values: [Any], _ duration: Double, at time: Double, key: String) {
        let a = CAKeyframeAnimation(keyPath: keyPath)
        a.values = values
        a.duration = duration
        a.beginTime = time
        a.calculationMode = .linear
        layer.add(a, forKey: key)
    }

    /// Set the model value, then animate from whatever is on screen, so interruptions never jump.
    private func animate(_ layer: CALayer, _ keyPath: String, to value: Any, _ duration: Double, key: String) {
        let from = layer.presentation()?.value(forKeyPath: keyPath) ?? layer.value(forKeyPath: keyPath)
        layer.removeAnimation(forKey: key)
        layer.setValue(value, forKeyPath: keyPath)
        guard duration > 0, let from else { return }
        let a = CABasicAnimation(keyPath: keyPath)
        a.fromValue = from
        a.toValue = value
        a.duration = duration
        a.timingFunction = CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1)
        layer.add(a, forKey: key)
    }

    /// An egg of soot ringed with uneven, slightly curling hairs, and one long cowlick at the top left.
    /// Variants jitter the hairs so the outline can boil like a redrawn line.
    static func fuzzPath(variant: Int) -> CGPath {
        var seed = UInt64(0x5007)
        func random() -> CGFloat {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            return CGFloat(seed >> 33) / CGFloat(1 << 31)
        }
        var boil = UInt64(0x9E37 &+ UInt64(variant) &* 0x85EB)
        func wobble() -> CGFloat {
            guard variant > 0 else { return 0 }
            boil = boil &* 6364136223846793005 &+ 1442695040888963407
            return CGFloat(boil >> 33) / CGFloat(1 << 31) - 0.5
        }
        let c = canvas / 2, hairs = 21, spacing = 2 * CGFloat.pi / CGFloat(hairs)
        func rim(_ a: CGFloat) -> CGFloat { radius * (1 + 0.035 * cos(2 * a)) - 0.3 * sin(a) }
        func point(_ r: CGFloat, _ a: CGFloat) -> CGPoint { CGPoint(x: c + r * cos(a), y: c + r * 0.95 * sin(a)) }
        let path = CGMutablePath()
        for i in 0..<hairs {
            let a = CGFloat(i) * spacing + (random() - 0.5) * 0.18 + wobble() * 0.08
            let cowlick = i == 6
            let length = cowlick ? 4.8 : 1.3 + random() * 2.1 + wobble() * 0.6
            let curl = (cowlick ? 0.38 : (random() - 0.4) * 0.22) + wobble() * 0.1
            let half = spacing * (0.34 + random() * 0.1)
            let r0 = rim(a), tip = r0 + length
            if i == 0 { path.move(to: point(rim(a - half), a - half)) } else { path.addLine(to: point(rim(a - half), a - half)) }
            path.addQuadCurve(to: point(tip, a + curl - 0.045), control: point(r0 + length * 0.55, a - half * 0.3 + curl * 0.5))
            path.addQuadCurve(to: point(tip, a + curl + 0.045), control: point(tip + 0.35, a + curl))
            path.addQuadCurve(to: point(rim(a + half), a + half), control: point(r0 + length * 0.55, a + half * 0.3 + curl * 0.5))
        }
        path.closeSubpath()
        return path
    }

    /// A fine wire arm from the body's side, curving up to a three-fingered hand.
    private static func armPath(right: Bool) -> CGPath {
        let c = canvas / 2, s: CGFloat = right ? 1 : -1
        let p = CGMutablePath()
        let hand = CGPoint(x: c + s * 9.6, y: c + 10.2)
        p.move(to: CGPoint(x: c + s * 6.4, y: c - 2))
        p.addCurve(to: hand, control1: CGPoint(x: c + s * 12.4, y: c + 0.5), control2: CGPoint(x: c + s * 7.6, y: c + 6.5))
        for (dx, dy) in [(-0.9, 1.3), (0.2, 1.6), (1.2, 1.0)] {
            p.move(to: hand)
            p.addLine(to: CGPoint(x: hand.x + s * dx, y: hand.y + dy))
        }
        return p
    }
}

/// One eye: a white ellipse, a pupil and an upper lid, all clipped to the ellipse.
private final class Eye {
    /// Squashes for blinks without touching the lid's pose.
    let blinker = CALayer()
    let pupil = CALayer()
    let lid = CAShapeLayer()
    private let size: CGSize

    init(center: CGPoint, size: CGSize, pupil r: CGFloat) {
        self.size = size
        blinker.bounds = CGRect(origin: .zero, size: size)
        blinker.position = center
        let ellipse = CGPath(ellipseIn: blinker.bounds, transform: nil)
        let white = CAShapeLayer()
        white.path = ellipse
        white.fillColor = Theme.ink.cgColor
        let mask = CAShapeLayer()
        mask.path = ellipse
        blinker.mask = mask
        pupil.bounds = CGRect(x: 0, y: 0, width: r * 2, height: r * 2.15)
        pupil.cornerRadius = r
        pupil.backgroundColor = Sprite.pupil.cgColor
        let lidSize = CGSize(width: size.width * 2.6, height: size.height * 1.2)
        lid.bounds = CGRect(origin: .zero, size: lidSize)
        lid.anchorPoint = CGPoint(x: 0.5, y: 0)
        lid.path = CGPath(ellipseIn: lid.bounds, transform: nil)
        lid.fillColor = Sprite.charcoal.cgColor
        [white, pupil, lid].forEach(blinker.addSublayer)
    }

    func pupilPosition(_ gaze: CGVector) -> CGPoint {
        let rx = size.width / 2 - pupil.bounds.width / 2 - 0.25, ry = size.height / 2 - pupil.bounds.height / 2 - 0.25
        let g = CGVector(dx: max(-1, min(1, gaze.dx)), dy: max(-1, min(1, gaze.dy)))
        return CGPoint(x: size.width / 2 + g.dx * rx, y: size.height / 2 + g.dy * ry)
    }

    /// Lid bottom edge from just above the eye (open) to its lower rim (shut).
    func lidPosition(_ amount: CGFloat) -> CGPoint {
        CGPoint(x: size.width / 2, y: size.height * (1 - max(0, min(1, amount))) - (amount >= 1 ? 0.6 : 0))
    }
}
