// Draws Mote (the island's soot sprite) as the project logo. Same hair math as Sprite.fuzzPath.
// Usage: swift scripts/make-logo.swift > docs/images/mote.svg
import Foundation
typealias P = (x: Double, y: Double)
var seed = UInt64(0x5007)
func random() -> Double { seed = seed &* 6364136223846793005 &+ 1442695040888963407; return Double(seed >> 33) / Double(1 << 31) }
let c = 14.0, radius = 7.4, hairs = 21, spacing = 2 * Double.pi / Double(hairs)
func rim(_ a: Double) -> Double { radius * (1 + 0.035 * cos(2 * a)) - 0.3 * sin(a) }
func pt(_ r: Double, _ a: Double) -> P { (c + r * cos(a), c + r * 0.95 * sin(a)) }
func f(_ p: P) -> String { String(format: "%.2f %.2f", p.x, p.y) }
var d = ""
for i in 0..<hairs {
    let a = Double(i) * spacing + (random() - 0.5) * 0.18
    let cow = i == 6
    let length = cow ? 4.8 : 1.3 + random() * 2.1
    let curl = cow ? 0.38 : (random() - 0.4) * 0.22
    let half = spacing * (0.34 + random() * 0.1)
    let r0 = rim(a), tip = r0 + length
    d += (i == 0 ? "M" : "L") + f(pt(rim(a - half), a - half))
    d += "Q" + f(pt(r0 + length * 0.55, a - half * 0.3 + curl * 0.5)) + " " + f(pt(tip, a + curl - 0.045))
    d += "Q" + f(pt(tip + 0.35, a + curl)) + " " + f(pt(tip, a + curl + 0.045))
    d += "Q" + f(pt(r0 + length * 0.55, a + half * 0.3 + curl * 0.5)) + " " + f(pt(rim(a + half), a + half))
}
d += "Z"
func eye(_ cx: Double, _ cy: Double, _ w: Double, _ h: Double, _ pr: Double) -> String {
    // y-up → SVG; pupil glances a little right and down, like the resting pose.
    let y = 28 - cy
    return "<ellipse cx=\"\(cx)\" cy=\"\(y)\" rx=\"\(w/2)\" ry=\"\(h/2)\" fill=\"#EEEBE5\"/><ellipse cx=\"\(cx + 0.35)\" cy=\"\(y + 0.3)\" rx=\"\(pr)\" ry=\"\(pr * 1.075)\" fill=\"#131110\"/>"
}
print("""
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="256" height="256" role="img" aria-label="Agent Island: Mote, a soot sprite">
<rect width="64" height="64" rx="14" fill="#EEEBE5"/>
<g transform="translate(5 5) scale(2.1)">
<g transform="translate(0 28) scale(1 -1)"><path d="\(d)" fill="#2B2825"/></g>
\(eye(c - 2.9, c + 0.9, 5.0, 5.8, 1.3))\(eye(c + 3.0, c + 1.3, 4.5, 5.2, 1.2))
</g>
</svg>
""")
