using ArchivalSync.Core;
using ArchivalSync.Model;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App.Views;

/// <summary>
/// Setting up a folder: choosing it, then connecting a bucket or joining a hosted network, or
/// opening one that is already set up. The fields are drafts the view keeps until sent.
/// </summary>
public sealed partial class SetupView : UserControl
{
    private readonly AppShell shell;
    private readonly Window owner;
    private Folder? folder;

    public SetupView(AppShell shell, Window owner)
    {
        this.shell = shell;
        this.owner = owner;
        InitializeComponent();
        BucketMachine.Text = JoinMachine.Text = Environment.MachineName;
        User.Text = Environment.UserName;
    }

    public void Render(State state, bool adding)
    {
        folder = state.Folder;
        if (folder is null)
        {
            return;
        }
        FoldersLink.Visibility = folder.Folders.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        ChosenText.Text = folder.Chosen ?? Copy.T("setup.folder.none");
        ChooseButton.IsEnabled = !folder.SettingUp;
        OpenButton.IsEnabled = folder.Chosen is not null && !folder.SettingUp;
        BucketForm.Visibility = folder.Cloud ? Visibility.Collapsed : Visibility.Visible;
        JoinForm.Visibility = folder.Cloud ? Visibility.Visible : Visibility.Collapsed;
        ConnectButton.Content = Copy.T(folder.SettingUp ? "setup.bucket.connecting" : "setup.bucket.submit");
        JoinButton.Content = Copy.T(folder.SettingUp ? "setup.join.waiting" : "setup.join");
        Enable();
    }

    private void Enable()
    {
        var ready = folder is { Chosen: not null, SettingUp: false };
        var filled = new[] { Endpoint.Text, Region.Text, BucketName.Text, AccessKeyId.Text, SecretAccessKey.Password, BucketMachine.Text, User.Text }
            .All(text => text.Trim().Length > 0);
        ConnectButton.IsEnabled = ready && filled;
        JoinButton.IsEnabled = ready && JoinMachine.Text.Trim().Length > 0;
    }

    private void OnTyped(object sender, RoutedEventArgs e) => Enable();

    private void OnFolders(object sender, RoutedEventArgs e) => shell.OpenSettings();

    private void OnChoose(object sender, RoutedEventArgs e) => shell.Send(new Event.ChooseFolder(), owner);

    private void OnOpen(object sender, RoutedEventArgs e) => shell.Send(new Event.OpenFolder(), owner);

    private void OnConnect(object sender, RoutedEventArgs e)
    {
        var bucket = new Bucket(
            Endpoint: Endpoint.Text.Trim(),
            Region: Region.Text.Trim(),
            BucketName: BucketName.Text.Trim(),
            Prefix: Prefix.Text.Trim(),
            AccessKeyId: AccessKeyId.Text.Trim(),
            SecretAccessKey: SecretAccessKey.Password.Trim(),
            SessionToken: null);
        shell.Send(new Event.ConnectBucket(BucketMachine.Text.Trim(), User.Text.Trim(), bucket), owner);
    }

    private void OnJoin(object sender, RoutedEventArgs e) =>
        shell.Send(new Event.JoinNetwork(JoinMachine.Text.Trim()), owner);
}
