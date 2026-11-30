import SwiftUI

/// Elvora's stepped E: the app icon's mark, used wherever the brand is drawn in SwiftUI.
struct ElvoraMark: View {
    let size: CGFloat
    var color = Color(red: 0.957, green: 0.965, blue: 0.984)
    var glow = false

    var body: some View {
        ZStack {
            if glow {
                ElvoraGlyph().fill(color.opacity(0.16))
                    .frame(width: size * 1.1, height: size * 1.1).blur(radius: size * 0.12)
            }
            ElvoraGlyph().fill(color)
                .frame(width: size, height: size)
                .shadow(color: .black.opacity(0.45), radius: size * 0.03, y: size * 0.02)
        }
        .frame(width: size * 1.24, height: size * 1.24)
    }
}

/// The mark itself: an offset stem and three solid arms, so it stays legible from a 30 pt badge
/// up to the 300 pt portrait.
struct ElvoraGlyph: Shape {
    func path(in rect: CGRect) -> Path {
        let w = rect.width
        let h = rect.height
        let corner = w * 0.012
        let bars = [
            CGRect(x: rect.minX + w * 0.18, y: rect.minY + h * 0.22, width: w * 0.14, height: h * 0.56),
            CGRect(x: rect.minX + w * 0.26, y: rect.minY + h * 0.22, width: w * 0.56, height: h * 0.14),
            CGRect(x: rect.minX + w * 0.10, y: rect.minY + h * 0.43, width: w * 0.72, height: h * 0.14),
            CGRect(x: rect.minX + w * 0.26, y: rect.minY + h * 0.64, width: w * 0.56, height: h * 0.14),
        ]
        var path = Path()
        for bar in bars {
            path.addRoundedRect(in: bar, cornerSize: CGSize(width: corner, height: corner))
        }
        return path
    }
}
