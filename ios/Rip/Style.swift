import SwiftUI

extension Color {
    #if os(iOS)
    /// Black in the dark even on a sheet, whose elevation would lift the system colour to grey.
    static let grouped = Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? .black : .systemGroupedBackground })
    static let card = Color(uiColor: .secondarySystemGroupedBackground)
    #else
    static let grouped = Color(nsColor: .windowBackgroundColor)
    static let card = Color(nsColor: .quaternarySystemFill)
    #endif
}

extension View {
    /// Liquid Glass where the system has it, for the controls floating over content.
    @ViewBuilder func glass(in shape: some Shape) -> some View {
        if #available(iOS 26, macOS 26, *) {
            glassEffect(.regular.interactive(), in: shape)
        } else {
            background(.ultraThinMaterial, in: shape)
        }
    }
}

/// The Camelot wheel's colours, by the analyser's key names: minor keys on the inner ring (A), major on the outer (B).
private let camelot: [String: UInt32] = [
    "G#m": 0x56F1DA, "B": 0x01EDCA, "D#m": 0x7DF2AA, "F#": 0x3CEE81, "A#m": 0xAEF589, "C#": 0x86F24F,
    "Fm": 0xE8DAA1, "G#": 0xDFCA73, "Cm": 0xFDBFA7, "D#": 0xFFA07C, "Gm": 0xFDAFB7, "A#": 0xFF8C92,
    "Dm": 0xFDAACC, "F": 0xFF7AB4, "Am": 0xF2ABE4, "C": 0xEE82D9, "Em": 0xDDB4FD, "G": 0xCE8FFF,
    "Bm": 0xBED0FC, "D": 0x9FB6FF, "F#m": 0xA9E1FC, "A": 0x7FD3FF, "C#m": 0x8EEEF0, "E": 0x57E8EB,
]

/// A track's tempo and its key on the Camelot wheel's colour.
struct Tempo: View {
    let bpm: Double?
    let key: String?

    var body: some View {
        HStack(spacing: 6) {
            if let bpm { Text("\(Int(bpm.rounded())) BPM") }
            if let key, !key.isEmpty {
                let rgb = camelot[key] ?? 0xD1D1D6
                Text(key)
                    .font(.caption.bold())
                    .foregroundStyle(Color(red: 0.11, green: 0.11, blue: 0.12))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color(red: Double(rgb >> 16) / 255, green: Double(rgb >> 8 & 0xFF) / 255, blue: Double(rgb & 0xFF) / 255),
                                in: .rect(cornerRadius: 6))
            }
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
        .monospacedDigit()
        .lineLimit(1)
        .fixedSize()
    }
}

/// A 64-pt row: artwork, title over subtitle, and what trails them; list separators start under the title.
struct SongRow<Art: View, Trailing: View>: View {
    let title: String
    let subtitle: String
    @ViewBuilder let art: Art
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: 12) {
            art.frame(width: 48, height: 48).clipShape(.rect(cornerRadius: 10))
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.callout.weight(.semibold)).lineLimit(1)
                Text(subtitle).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
            trailing
        }
        .frame(minHeight: 64)
        .contentShape(Rectangle())
    }
}

/// Levels as bars across the width, with a pink mark at each cut, a fraction of the width, and while a track plays
/// its part played tinted, from its start to the playhead.
struct Waveform: View {
    let peaks: [Float]
    let cuts: [Double]
    var played: Range<Double>?

    var body: some View {
        Canvas { context, size in
            let (mid, step) = (size.height / 2, size.width / CGFloat(max(peaks.count, 1)))
            let tinted = played.map { size.width * $0.lowerBound..<size.width * min(max($0.upperBound, $0.lowerBound), 1) }
            let playhead = tinted?.upperBound
            var (heard, played) = (Path(), Path())
            for (i, peak) in peaks.enumerated() {
                let height = max(CGFloat(peak) * size.height, 1)
                let bar = CGRect(x: CGFloat(i) * step, y: mid - height / 2, width: max(step - 0.5, 0.5), height: height)
                if tinted?.contains(bar.minX) == true { played.addRect(bar) } else { heard.addRect(bar) }
            }
            context.fill(heard, with: .color(.primary.opacity(0.7)))
            context.fill(played, with: .color(.accentColor.opacity(0.75)))
            for cut in cuts {
                context.fill(Path(CGRect(x: size.width * cut - 1, y: 0, width: 2, height: size.height)), with: .color(.accentColor))
            }
            if let playhead {
                context.fill(Path(CGRect(x: playhead - 1, y: 0, width: 2, height: size.height)), with: .color(.primary))
            }
        }
    }
}
