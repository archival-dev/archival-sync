import ArchivalSyncKit
import SwiftUI

struct HistoryView: View {
    @Environment(Model.self) private var model

    var body: some View {
        if case .graph(let path, let node) = model.state.route {
            let graph = model.state.graph.flatMap { $0.path == path ? $0 : nil }
            let selected = graph?.nodes.first { $0.id == node }
            let pinned = model.state.pins?[path]
            VStack(spacing: 0) {
                HStack(spacing: 12) {
                    Breadcrumbs(root: Copy.graphRoot, path: path) { prefix in
                        model.send(.navigate(.graph(path: prefix, node: nil)))
                    }
                    Spacer()
                    if let graph {
                        Button(Copy.graphBrowse) {
                            model.send(.navigate(.browser(commit: nil, path: folder(of: graph))))
                        }
                        if deletable(graph) {
                            Button(Copy.revisionDeleteHistory, role: .destructive) {
                                model.send(.deleteWithHistory(path: graph.path))
                            }
                            .disabled(model.state.working != nil)
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                Divider()
                if let graph {
                    if graph.nodes.isEmpty {
                        ContentUnavailableView(Copy.graphEmpty, systemImage: "arrow.triangle.branch")
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        Legend(lanes: graph.lanes)
                        GraphList(graph: graph, selected: node, pinned: graph.folder ? nil : pinned) { id in
                            model.send(.navigate(.graph(path: path, node: id)))
                        }
                    }
                } else {
                    Loading(title: Copy.graphLoading, systemImage: "arrow.triangle.branch")
                }
            }
            .inspector(isPresented: Binding {
                selected != nil
            } set: { shown in
                if !shown { model.send(.navigate(.graph(path: path, node: nil))) }
            }) {
                if let graph, let selected {
                    RevisionView(graph: graph, node: selected, pinned: pinned)
                        .inspectorColumnWidth(min: 260, ideal: 300, max: 420)
                }
            }
        }
    }

    private func deletable(_ graph: Graph) -> Bool {
        let state = model.state
        return state.owner && !state.readOnly && !graph.path.isEmpty && graph.nodes.contains { !$0.deleted }
    }
}

private func folder(of graph: Graph) -> String {
    graph.folder ? graph.path : Format.parent(of: graph.path)
}

private enum Lane {
    static let width: CGFloat = 20
    static let row: CGFloat = 36
    private static let colors: [Color] = [
        .primary,
        Color(red: 0xFE / 255, green: 0x83 / 255, blue: 0x00 / 255),
        Color(red: 0x19 / 255, green: 0xA2 / 255, blue: 0x8A / 255),
        Color(red: 0x00 / 255, green: 0xD6 / 255, blue: 0x76 / 255),
        Color(red: 0xE8 / 255, green: 0x79 / 255, blue: 0xF9 / 255),
        Color(red: 0x22 / 255, green: 0xD3 / 255, blue: 0xEE / 255),
        Color(red: 0xFF / 255, green: 0xBF / 255, blue: 0x00 / 255),
        Color(red: 0xFB / 255, green: 0x71 / 255, blue: 0x85 / 255),
    ]

    static func color(_ lane: UInt32) -> Color {
        colors[Int(lane) % colors.count]
    }

    static func x(_ lane: UInt32) -> CGFloat {
        width / 2 + CGFloat(lane) * width
    }

    static func y(_ row: UInt32) -> CGFloat {
        Lane.row / 2 + CGFloat(row) * Lane.row
    }
}

private struct Legend: View {
    let lanes: [String]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 14) {
                ForEach(lanes.indices, id: \.self) { index in
                    HStack(spacing: 5) {
                        Circle().fill(Lane.color(UInt32(index))).frame(width: 7, height: 7)
                        Text(lanes[index]).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
    }
}

/// A line from a node down to one of the nodes it was made from.
private struct Edge {
    let from: Node
    let to: Node

    var lane: UInt32 { from.lane != 0 ? from.lane : to.lane }

    var path: Path {
        let (x1, y1) = (Lane.x(from.lane), Lane.y(from.row))
        let (x2, y2) = (Lane.x(to.lane), Lane.y(to.row))
        var path = Path()
        path.move(to: CGPoint(x: x1, y: y1))
        if x1 != x2 {
            let bend = y1 + Lane.row / 2
            path.addCurve(
                to: CGPoint(x: x2, y: y1 + Lane.row),
                control1: CGPoint(x: x1, y: bend),
                control2: CGPoint(x: x2, y: bend)
            )
        }
        path.addLine(to: CGPoint(x: x2, y: y2))
        return path
    }
}

private struct GraphList: View {
    let graph: Graph
    let selected: String?
    let pinned: String?
    let open: (String) -> Void

    var body: some View {
        let crossing = edgesCrossingRows
        let bands = sessionBands
        let gutter = CGFloat(graph.lanes.count) * Lane.width
        ScrollView {
            LazyVStack(spacing: 0) {
                ForEach(Array(graph.nodes.enumerated()), id: \.element.id) { index, node in
                    Button {
                        open(node.id)
                    } label: {
                        HStack(spacing: 10) {
                            Canvas { context, _ in
                                draw(node, edges: crossing[index], in: &context)
                            }
                            .frame(width: gutter, height: Lane.row)
                            row(node)
                        }
                        .padding(.leading, 12)
                        .frame(height: Lane.row)
                        .background(background(node, banded: bands[index]))
                        .overlay(alignment: .leading) {
                            if node.id == selected {
                                Rectangle().fill(Color.accentColor).frame(width: 3)
                            }
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var edgesCrossingRows: [[Edge]] {
        var crossing = [[Edge]](repeating: [], count: graph.nodes.count)
        for node in graph.nodes {
            for parent in node.parents where Int(parent) < graph.nodes.count {
                let edge = Edge(from: node, to: graph.nodes[Int(parent)])
                let rows = Int(min(node.row, parent))...Int(max(node.row, parent))
                for row in rows where row < crossing.count {
                    crossing[row].append(edge)
                }
            }
        }
        return crossing
    }

    private var sessionBands: [Bool] {
        var band = false
        var last: String?
        return graph.nodes.map { node in
            if let last, last != node.session { band.toggle() }
            last = node.session
            return band
        }
    }

    private func background(_ node: Node, banded: Bool) -> Color {
        if node.id == selected { return Color.accentColor.opacity(0.14) }
        return banded ? Color.primary.opacity(0.04) : .clear
    }

    private func draw(_ node: Node, edges: [Edge], in context: inout GraphicsContext) {
        context.translateBy(x: 0, y: -CGFloat(node.row) * Lane.row)
        for edge in edges {
            context.stroke(edge.path, with: .color(Lane.color(edge.lane)), lineWidth: 1.5)
        }
        let radius: CGFloat = node.head ? 6 : 4.5
        let center = CGPoint(x: Lane.x(node.lane), y: Lane.y(node.row))
        let circle = Path(ellipseIn: CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2))
        let color = Lane.color(node.lane)
        let canvas = Color(nsColor: .windowBackgroundColor)
        if node.detached {
            context.fill(circle, with: .color(canvas))
            context.stroke(circle, with: .color(color), style: StrokeStyle(lineWidth: 1.5, dash: [2, 2]))
        } else if node.tip {
            context.fill(circle, with: .color(canvas))
            context.stroke(circle, with: .color(color), lineWidth: 1.5)
        } else {
            context.fill(circle, with: .color(color))
            context.stroke(circle, with: .color(canvas), lineWidth: 1.5)
        }
    }

    private func row(_ node: Node) -> some View {
        HStack(spacing: 10) {
            Text(Format.time(node.timeMs))
                .foregroundStyle(.secondary)
                .frame(width: 200, alignment: .leading)
            Text(node.machine)
                .fontWeight(.semibold)
                .frame(width: 130, alignment: .leading)
            Text(node.user).foregroundStyle(.secondary)
            Text(node.kind.text).foregroundStyle(.secondary)
            Text(detail(node)).foregroundStyle(.secondary)
            if node.head { Badge(Copy.graphBadgeHead, .green) }
            if node.tip { Badge(Copy.graphBadgeUnmerged, .orange) }
            if node.detached { Badge(Copy.graphBadgeDetached, .gray) }
            if pinned == node.id { Badge(Copy.graphBadgeCheckedOut, .blue) }
            if node.deleted { Badge(Copy.graphBadgePurged, .red) }
            Spacer(minLength: 0)
        }
        .lineLimit(1)
        .monospacedDigit()
        .padding(.trailing, 12)
    }

    private func detail(_ node: Node) -> String {
        if graph.folder { return Copy.graphRowFiles(count: Int(node.paths)) }
        return node.size.map(Format.bytes) ?? Copy.graphRowDeleted
    }
}

private struct RevisionView: View {
    @Environment(Model.self) private var model
    let graph: Graph
    let node: Node
    let pinned: String?

    var body: some View {
        let state = model.state
        let file = !graph.folder
        let path = graph.path
        let kept = !node.deleted
        Form {
            Section {
                LabeledContent(Copy.revisionPath, value: path.isEmpty ? Copy.graphRoot : path)
                LabeledContent(Copy.revisionId) {
                    Text(Format.hash(node.id)).monospaced().textSelection(.enabled)
                }
                LabeledContent(Copy.revisionTime, value: Format.time(node.timeMs))
                LabeledContent(Copy.revisionMachine, value: node.machine)
                LabeledContent(Copy.revisionUser, value: node.user)
                LabeledContent(Copy.revisionKind, value: node.kind.text)
                LabeledContent(Copy.revisionSize, value: size(file: file))
                if node.deleted {
                    Text(Copy.revisionPurged).foregroundStyle(.secondary)
                }
            } header: {
                HStack {
                    Text(Copy.revisionTitle)
                    Spacer()
                    Button(Copy.revisionClose) {
                        model.send(.navigate(.graph(path: path, node: nil)))
                    }
                    .buttonStyle(.link)
                }
            }
            Section {
                if file, kept, let size = node.size {
                    Button(Copy.revisionDownload) {
                        model.send(.download(path: path, size: size, at: .rev(node.id)))
                    }
                }
                Button(Copy.revisionBrowse) {
                    model.send(.navigate(.browser(commit: node.commit, path: folder(of: graph))))
                }
                if file, kept, state.pins != nil, node.size != nil, pinned != node.id {
                    Button(Copy.revisionCheckOut) { model.send(.checkOut(path: path, rev: node.id)) }
                }
                if pinned != nil {
                    Button(Copy.revisionReturn) { model.send(.returnToMain(path: path)) }
                }
                if !state.readOnly, file, kept, node.tip {
                    Button(Copy.revisionPromote) { model.send(.promote(path: path, rev: node.id)) }
                }
                if !state.readOnly, file, kept, node.onMain, !node.head {
                    Button(Copy.revisionReset) { model.send(.reset(path: path, rev: node.id)) }
                }
                if !state.readOnly, !file, kept, node.row > 0 {
                    Button(Copy.revisionResetFolder) { model.send(.resetFolder(path: path, commit: node.commit)) }
                }
            }
            .disabled(state.working != nil)
        }
        .formStyle(.grouped)
    }

    private func size(file: Bool) -> String {
        if !file { return Copy.revisionFiles(count: Int(node.paths)) }
        return node.size.map(Format.bytes) ?? Copy.revisionDeleted
    }
}
