import SwiftUI

/// The panel's one button vocabulary. Every action is 28pt high on the control radius;
/// only its role changes the fill.
enum ActionRole {
    /// The decision you're most likely to make: an ink fill with dark text. One per card.
    case primary
    /// Every other decision: a raised lift that brightens under the pointer.
    case secondary
    /// A way out or around (answer in the terminal, type another answer): text only.
    case quiet
}

private struct ActionSurface: ViewModifier {
    let role: ActionRole
    let hover: Bool
    /// A staged response turns its button back into a secondary "Undo".
    let staged: Bool

    private var effective: ActionRole { staged && role == .primary ? .secondary : role }

    func body(content: Content) -> some View {
        content
            // Weight follows the role, so a staged primary's "Undo" keeps its width.
            .font(role == .primary ? TextStyle.labelStrong : role == .quiet ? TextStyle.label : TextStyle.labelMedium)
            .foregroundStyle(effective == .primary ? Color.black.opacity(0.85) : effective == .quiet ? secondary : ink)
            .padding(.horizontal, effective == .quiet ? Space.s : Space.l)
            .frame(height: Metrics.control)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(fill))
            .contentShape(Rectangle())
    }

    private var fill: Color {
        switch effective {
        case .primary: return ink
        case .secondary: return Color.white.opacity(hover ? Lift.selected : Lift.raised)
        case .quiet: return Color.white.opacity(hover ? Lift.block : 0)
        }
    }
}

extension View {
    /// Shapes a button label in the panel's shared style.
    func actionSurface(_ role: ActionRole, hover: Bool = false, staged: Bool = false) -> some View {
        modifier(ActionSurface(role: role, hover: hover, staged: staged))
    }

    /// The shared single-line text field look: block lift, control radius, control height.
    func fieldSurface() -> some View {
        textFieldStyle(.plain)
            .font(TextStyle.label)
            .padding(.horizontal, Space.m)
            .frame(height: Metrics.control)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.block)))
    }
}

/// A shortcut printed beside its action ("⌘Y"). Its ink keeps 4.5:1 on every surface it sits on:
/// dark on the primary's ink fill, `secondary` (never `muted`) on raised and hovered lifts.
struct KeyHint: View {
    let keys: String
    var onPrimary = false

    init(_ keys: String, onPrimary: Bool = false) {
        self.keys = keys
        self.onPrimary = onPrimary
    }

    var body: some View {
        Text(keys)
            .font(TextStyle.label.monospacedDigit())
            .foregroundStyle(onPrimary ? Color.black.opacity(0.6) : secondary)
            .accessibilityHidden(true)
    }
}

/// A section's quiet heading inside the panel.
struct SectionTitle: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(TextStyle.metaStrong)
            .foregroundStyle(secondary)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A full-width hairline between panel regions.
struct Hairline: View {
    var body: some View {
        Rectangle().fill(Color.white.opacity(Lift.block)).frame(height: Metrics.hairline)
    }
}
