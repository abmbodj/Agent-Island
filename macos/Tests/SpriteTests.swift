// Run: swiftc -parse-as-library macos/AgentIsland/{Sprite,IslandMotion,Theme}.swift macos/Tests/SpriteTests.swift -o /tmp/agent-island-sprite-tests && /tmp/agent-island-sprite-tests
import AppKit
import QuartzCore

@main
struct SpriteTests {
    static func main() {
        // Mote never shows a state the core didn't report, and the strongest one wins.
        assert(SpriteMood(SpriteSignals()) == .resting)
        assert(SpriteMood(SpriteSignals(working: true)) == .working)
        assert(SpriteMood(SpriteSignals(working: true, composing: true)) == .composing)
        assert(SpriteMood(SpriteSignals(error: true, working: true, composing: true)) == .concerned)
        assert(SpriteMood(SpriteSignals(attention: 2, error: true, working: true)) == .asking)
        assert(SpriteMood.asking.pose(open: false).reach, "A request raises a hand")
        assert(!SpriteMood.working.pose(open: false).reach)

        // Travel ends exactly on the seat and carries position and velocity through a reversal.
        let home = CGPoint(x: 200, y: 184), shoulder = CGPoint(x: 120, y: 184)
        var travel = SpriteTravel(at: home)
        assert(!travel.retarget(home, at: 10), "An unchanged seat must not restart")
        assert(travel.retarget(shoulder, at: 10))
        assert(travel.frames.last!.p == shoulder)
        let before = travel.state(at: 10.15)
        assert(travel.retarget(home, at: 10.15))
        let after = travel.state(at: 10.15)
        assert(before.p == after.p && before.v == after.v && before.o == after.o, "Reversal must not jump")
        assert(travel.frames.last!.p == home)
        let settled = travel.state(at: 20)
        assert(settled.p == home && settled.v == .zero)

        // A delayed move holds still first, then goes.
        var delayed = SpriteTravel(at: home)
        delayed.retarget(shoulder, at: 0, delay: 0.18)
        assert(delayed.state(at: 0.1).p == home)
        assert(delayed.state(at: 0.4).p.x < home.x - 10)

        // Stretch preserves area: whatever the velocity, the scale determinant stays 1.
        var moving = SpriteTravel.State(p: home)
        moving.v = CGVector(dx: -900, dy: 40)
        let t = SpriteTravel.bodyTransform(moving)
        let det = t.m11 * t.m22 - t.m12 * t.m21
        assert(abs(det - 1) < 0.0001)
        print("SpriteTests passed")
    }
}
