// A clean full-screen stage for the demo: a blurred picture on every display, with the island above it.
// Runs stage.py underneath and turns key presses into its Enter. Usage: backdrop <picture> <stage.py>
import AppKit
import CoreImage

let arguments = CommandLine.arguments
guard arguments.count == 3, let picture = CIImage(contentsOf: URL(fileURLWithPath: arguments[1])) else {
    print("usage: backdrop <picture> <stage.py>")
    exit(1)
}

/// Blurred once. Clamping first keeps the edges from fading to transparent.
let blurred: CGImage = {
    let soft = picture.clampedToExtent().applyingGaussianBlur(sigma: Double(picture.extent.width) / 140)
    return CIContext().createCGImage(soft, from: picture.extent)!
}()

final class Stage: NSWindow {
    let title_ = NSTextField(labelWithString: "Agent Island")
    let notes = NSTextField(wrappingLabelWithString: "")
    let hint = NSTextField(labelWithString: "")

    init(_ screen: NSScreen) {
        super.init(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
        let view = NSView(frame: NSRect(origin: .zero, size: screen.frame.size))
        view.wantsLayer = true
        view.layer!.contents = blurred
        view.layer!.contentsGravity = .resizeAspectFill
        view.layer!.masksToBounds = true
        contentView = view
        isReleasedWhenClosed = false

        title_.font = .systemFont(ofSize: 34, weight: .semibold)
        notes.font = .systemFont(ofSize: 17)
        hint.font = .systemFont(ofSize: 13)
        notes.isHidden = true
        let stack = NSStackView(views: [title_, notes, hint])
        stack.orientation = .vertical
        stack.spacing = 14
        stack.translatesAutoresizingMaskIntoConstraints = false
        for label in [title_, notes, hint] {
            label.alignment = .center
            label.textColor = NSColor.white.withAlphaComponent(label === hint ? 0.5 : 0.92)
        }
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            stack.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -72),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: min(760, screen.frame.width - 80)),
        ])
    }

    override var canBecomeKey: Bool { true }
    // Cover the whole display, including the strip beside the notch.
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }
}

final class Demo: NSObject, NSApplicationDelegate {
    var stages: [Stage] = []
    let script = Process()
    let keys = Pipe()
    let output = Pipe()
    var buffer = ""
    var ready = false // the script is waiting for Enter, so a stray press can't skip ahead

    func applicationDidFinishLaunching(_ notification: Notification) {
        stages = NSScreen.screens.map(Stage.init)
        stages.forEach { $0.makeKeyAndOrderFront(nil) }
        NSApp.presentationOptions = [.hideDock, .hideMenuBar]
        NSApp.activate(ignoringOtherApps: true)

        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self else { return event }
            switch event.keyCode {
            case 36, 49, 124: self.next() // Return, Space, right arrow
            case 45: self.stages.forEach { $0.notes.isHidden.toggle() } // N
            case 12 where event.modifierFlags.contains(.command): NSApp.terminate(nil) // ⌘Q only: Esc also closes the island
            default: break
            }
            return nil
        }

        script.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        script.arguments = ["python3", "-u", arguments[2]]
        script.standardInput = keys
        script.standardOutput = output
        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty else { return }
            DispatchQueue.main.async { self?.read(String(decoding: data, as: UTF8.self)) }
        }
        script.terminationHandler = { _ in DispatchQueue.main.async { NSApp.terminate(nil) } }
        do { try script.run() } catch { NSApp.terminate(nil) }
    }

    func next() {
        guard ready else { return }
        ready = false
        keys.fileHandleForWriting.write(Data("\n".utf8))
    }

    func read(_ text: String) {
        buffer += text
        while let end = buffer.firstIndex(of: "\n") {
            let line = String(buffer[..<end]).replacingOccurrences(of: "\u{1B}\\[[0-9;]*[A-Za-z]", with: "", options: .regularExpression)
            buffer.removeSubrange(...end)
            show(line.trimmingCharacters(in: .whitespaces))
        }
    }

    /// The audience sees scene titles only. The script's notes stay hidden until N.
    func show(_ line: String) {
        if line.range(of: "^[0-9]\\. |^Close:", options: .regularExpression) != nil {
            ready = false
            let heading = line.hasPrefix("Close:") ? "Agent Island" : String(line.dropFirst(3))
            stages.forEach {
                $0.title_.stringValue = heading
                $0.notes.stringValue = line.hasPrefix("Close:") ? line : ""
                $0.hint.stringValue = ""
            }
        } else if line.hasPrefix("Say:") || line.hasPrefix("Do:") {
            stages.forEach { $0.notes.stringValue += ($0.notes.stringValue.isEmpty ? "" : "\n") + line }
        } else if line.hasPrefix("These REAL") || line.hasPrefix("- ") {
            // Names of your own sessions: only in the hidden notes.
            stages.forEach { $0.notes.stringValue += ($0.notes.stringValue.isEmpty ? "" : "\n") + line }
        } else if line.contains("Enter") {
            ready = true
            let waiting = line.contains("skips") ? "Waiting for your click in the island" : "Space to continue"
            stages.forEach { $0.hint.stringValue = "\(waiting)   ·   N notes   ·   ⌘Q quit" }
        } else if line.hasPrefix("→") {
            ready = false
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        // SIGTERM lets the script clear its invented sessions before it exits.
        if script.isRunning {
            script.terminate()
            script.waitUntilExit()
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let demo = Demo()
app.delegate = demo
app.run()
