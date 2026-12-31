using System.Windows;

namespace TaxPatcher.Desktop;

public partial class App : Application
{
    /// <summary>
    /// Honours the reduced-motion preference and the system animation setting. Views check it
    /// instead of animating unconditionally; nothing here affects game rendering.
    /// </summary>
    public static bool ReducedMotion { get; set; }

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        if (SystemParameters.ClientAreaAnimation == false)
        {
            ReducedMotion = true;
        }
    }
}
