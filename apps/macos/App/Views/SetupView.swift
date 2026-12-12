import ArchivalSyncKit
import SwiftUI

struct SetupView: View {
    @Environment(Model.self) private var model
    @State private var endpoint = ""
    @State private var region = ""
    @State private var bucket = ""
    @State private var prefix = ""
    @State private var accessKeyId = ""
    @State private var secretAccessKey = ""
    @State private var machine = Host.current().localizedName ?? ""
    @State private var user = NSFullUserName()

    var body: some View {
        if let folder = model.state.folder {
            let blocked = folder.chosen == nil || folder.settingUp
            GeometryReader { window in
            Form {
                Section {
                    LabeledContent {
                        Button(Copy.setupFolderChoose) { model.send(.chooseFolder) }
                            .disabled(folder.settingUp)
                    } label: {
                        Text(folder.chosen ?? Copy.setupFolderNone)
                            .foregroundStyle(folder.chosen == nil ? .secondary : .primary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                } header: {
                    VStack(alignment: .leading, spacing: 18) {
                        HStack(spacing: 10) {
                            Image("Logo")
                                .resizable()
                                .scaledToFit()
                                .frame(height: 32)
                            Text(Copy.setupTitle).font(.title2.bold())
                        }
                        .frame(maxWidth: .infinity)
                        Text(Copy.setupFolderTitle)
                    }
                }

                if folder.cloud {
                    Section {
                        TextField(Copy.setupNameLabel, text: $machine)
                        Button(folder.settingUp ? Copy.setupJoinWaiting : Copy.setupJoin) {
                            model.send(.connectHosted(machine: trimmed(machine)))
                        }
                        .disabled(blocked)
                        if folder.settingUp {
                            Button(Copy.confirmCancel) { model.send(.cancelSetup) }
                        }
                    } header: {
                        Text(Copy.setupJoinTitle)
                    } footer: {
                        footnote(Copy.setupJoinIntro)
                    }
                } else {
                    Section {
                        TextField(Copy.connectEndpoint, text: $endpoint)
                        TextField(Copy.connectRegion, text: $region)
                        TextField(Copy.connectBucket, text: $bucket)
                        TextField(Copy.connectPrefix, text: $prefix)
                        TextField(Copy.connectAccessKeyId, text: $accessKeyId)
                        SecureField(Copy.connectSecretAccessKey, text: $secretAccessKey)
                        TextField(Copy.setupNameLabel, text: $machine)
                        TextField(Copy.setupUserLabel, text: $user)
                        Button(folder.settingUp ? Copy.setupBucketConnecting : Copy.setupBucketSubmit, action: connect)
                            .disabled(blocked)
                    } header: {
                        Text(Copy.setupBucketTitle)
                    }
                }

                Section {
                    Button(Copy.setupOpen) { model.send(.openFolder) }
                        .disabled(blocked)
                } header: {
                    Text(Copy.setupOpenTitle)
                }
            }
            .formStyle(.grouped)
            .contentMargins(.horizontal, max(0, (window.size.width - 660) / 2), for: .scrollContent)
            }
            .toolbarBackground(.hidden, for: .windowToolbar)
        }
    }

    private func footnote(_ text: String) -> some View {
        Text(text).frame(maxWidth: .infinity, alignment: .leading)
    }

    private func trimmed(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func connect() {
        let bucket = Bucket(
            endpoint: trimmed(endpoint),
            region: trimmed(region),
            bucket: trimmed(bucket),
            prefix: trimmed(prefix),
            accessKeyId: trimmed(accessKeyId),
            secretAccessKey: trimmed(secretAccessKey),
            sessionToken: nil
        )
        model.send(.connectBucket(machine: trimmed(machine), user: trimmed(user), bucket: bucket))
    }
}
