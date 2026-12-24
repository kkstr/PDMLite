// Answers as `pdm-helper api` does, for the test of the client. The path asked for chooses the refusal.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;

static class FakeApi
{
    static void Main(string[] args)
    {
        string input = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false)).ReadToEnd();
        Dictionary<string, object> answer = new Dictionary<string, object>();
        if (input.Contains("\"/refused\"")) { answer["error"] = "there is already one"; answer["status"] = 409; }
        else if (input.Contains("\"/away\"")) answer["error"] = "the vault server can't be reached";
        else if (input.Contains("\"/signed-out\"")) { answer["error"] = "you are not signed in"; answer["signed_out"] = true; answer["status"] = 401; }
        else if (input.Contains("\"/older\"")) { answer["error"] = "the vault server is older"; answer["status"] = 404; answer["older"] = true; }
        else answer["ok"] = new Dictionary<string, object> { { "got", args[0] + " " + input } };
        byte[] bytes = Encoding.UTF8.GetBytes(new JavaScriptSerializer().Serialize(answer));
        Console.OpenStandardOutput().Write(bytes, 0, bytes.Length);
    }
}
