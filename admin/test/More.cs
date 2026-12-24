using System;
using System.IO;
using System.Linq;
using System.Windows.Forms;

namespace PdmLite.Test
{
    static partial class Program
    {
        /// <summary>A made-up property file, shaped as the Property Tab Builder writes them.</summary>
        static string PropertyFile(string folder, string name)
        {
            string path = Path.Combine(folder, name);
            File.WriteAllText(path, "<?xml version=\"1.0\" encoding=\"UTF-8\"?><CPTemplate><AppVersion>33</AppVersion><CPSheet><GroupBox Label=\"Data\">" +
                "<Control Type=\"TextBox\" Label=\"Part No:\" PropName=\"PartNo\"/>" +
                "<Control Type=\"TextBox\" Label=\"Description\" PropName=\"Description\"/>" +
                "<Control Type=\"ComboBox\" Label=\"Surface Treatment\" PropName=\"SurfaceTreatment\"><Data SourceType=\"List\"><Item>Zinc plated</Item><Item>Powder coat</Item></Data></Control>" +
                "<Control Type=\"TextBox\" Label=\"Drawing Office\" PropName=\"DrawnBy\"/>" +
                "<Control Type=\"ComboBox\" Label=\"Supplier Type\" PropName=\"SupplierType\"><Data SourceType=\"List\"><Item>Made</Item><Item>Bought</Item></Data></Control>" +
                "<Control Type=\"Number\" Label=\"Sheet Gauge\" PropName=\"Gauge\"/>" +
                "</GroupBox></CPSheet></CPTemplate>");
            return path;
        }

        static void MorePictures(AdminWindow window, FakeServer server, string tail, Action<string> next)
        {
            window.Open("Variables");
            Pick(window, "Surface Treatment");
            Picture(window, "variables" + tail);
            next("import");
            // A folder of its own: the scales are drawn side by side.
            string folder = Path.Combine(Path.GetTempPath(), "pdmlite-admin-draw-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(folder);
            try
            {
                window.PickFiles = delegate { return new[] { PropertyFile(folder, "Example.prtprp") }; };
                Press(window, "Import from property file...");
            }
            finally { Directory.Delete(folder, true); }

            window.Open("Workflow");
            Pump(200);
            Pick(window, "1  Check");
            Picture(window, "workflow" + tail);
            Scroller details = Seen<Scroller>(window).Last(s => s.Content.Controls.Count > 0);
            details.AutoScrollPosition = new System.Drawing.Point(0, 100000);
            Picture(window, "workflow-asks" + tail);
            Pick(window, "Released");
            Press(window, "New state");
            Picture(window, "workflow-refused" + tail);

            window.Open("History");
            Picture(window, "history" + tail);
            window.Open("Vault status");
            Picture(window, "status" + tail);

            // As small as the window can be made: nothing may be cut off there either.
            Press(window, "Refresh");
            window.ClientSize = window.MinimumSize - (window.Size - window.ClientSize);
            foreach (string page in new[] { "Users", "Groups", "Variables", "Workflow", "Jobs", "History", "Vault status" })
            {
                window.Open(page);
                Picture(window, "smallest-" + page.ToLowerInvariant().Replace(' ', '-') + tail);
            }
            window.Open("Workflow");
            next("drawing");
            Press(window, "Show drawing");
        }

    }
}
