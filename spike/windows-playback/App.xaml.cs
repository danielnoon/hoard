using Microsoft.UI.Xaml;

namespace Playback;

public partial class App : Application
{
    readonly Options options;
    MainWindow? window;

    internal App(Options options)
    {
        this.options = options;
        InitializeComponent();
        // Nothing that fails on one file may take the program down.
        UnhandledException += (_, e) =>
        {
            e.Handled = true;
            window?.Failed(e.Exception);
        };
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        window = new MainWindow(options);
        window.Activate();
    }
}
