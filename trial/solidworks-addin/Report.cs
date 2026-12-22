using System;
using System.Text;

namespace PdmLite.Trial
{
    /// <summary>Collects results as plain text, with the overall result on the first line.</summary>
    public class Report
    {
        readonly StringBuilder _text = new StringBuilder();
        int _passed;

        public int Failed { get; private set; }

        public void Heading(string text)
        {
            _text.AppendLine().AppendLine(text).AppendLine(new string('-', text.Length));
        }

        public void Info(string text)
        {
            _text.AppendLine("       " + text);
        }

        public bool Check(string what, bool ok, string detail)
        {
            if (ok) _passed++; else Failed++;
            _text.AppendLine((ok ? "PASS   " : "FAIL   ") + what +
                (string.IsNullOrEmpty(detail) ? "" : ": " + detail));
            return ok;
        }

        public override string ToString()
        {
            string result = Failed > 0 ? "RESULT: " + Failed + " FAILED, " + _passed + " passed"
                : _passed > 0 ? "RESULT: ALL " + _passed + " CHECKS PASSED"
                : "RESULT: read only, nothing was changed";
            return "PDMLite trial, " + DateTime.Now.ToString("yyyy-MM-dd HH:mm") + Environment.NewLine +
                result + Environment.NewLine + _text;
        }
    }
}
