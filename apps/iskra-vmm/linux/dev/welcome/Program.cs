// The page at http://docker.iskra:8080: it shows that Docker runs on Iskra. Everything on it is
// read from inside the container, when the page asks for it.
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json.Serialization;

var builder = WebApplication.CreateSlimBuilder(args);
// The port, 8080, is the base image's default.
builder.WebHost.ConfigureKestrel(o => o.AddServerHeader = false);
builder.Logging.SetMinimumLevel(LogLevel.Warning);
builder.Services.ConfigureHttpJsonOptions(o => o.SerializerOptions.TypeInfoResolverChain.Insert(0, Json.Default));
var app = builder.Build();

using var resource = typeof(Status).Assembly.GetManifestResourceStream("index.html")!;
using var copy = new MemoryStream();
resource.CopyTo(copy);
var page = copy.ToArray();
long visits = 0;

app.Use((context, next) =>
{
    var headers = context.Response.Headers;
    headers.XContentTypeOptions = "nosniff";
    headers.ContentSecurityPolicy =
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; " +
        "connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    headers.CacheControl = "no-store";
    return next();
});

app.MapGet("/", () =>
{
    Interlocked.Increment(ref visits);
    return Results.Bytes(page, "text/html; charset=utf-8");
});
app.MapGet("/api/status", () => new Status(
    Environment.MachineName,
    RuntimeInformation.FrameworkDescription,
    Read("/etc/os-release").Split('\n').FirstOrDefault(l => l.StartsWith("PRETTY_NAME="))?[12..].Trim('"') ?? "Linux",
    Read("/proc/sys/kernel/osrelease"),
    RuntimeInformation.ProcessArchitecture.ToString().ToLowerInvariant(),
    Environment.ProcessorCount,
    Environment.WorkingSet,
    long.TryParse(Read("/sys/fs/cgroup/memory.max"), out var limit) ? limit : null,
    (long)(DateTime.Now - Process.GetCurrentProcess().StartTime).TotalSeconds,
    Interlocked.Read(ref visits)));
app.MapGet("/healthz", () => "ok");
app.Run();

static string Read(string path)
{
    try { return File.ReadAllText(path).Trim(); }
    catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return ""; }
}

/// <param name="MemoryLimit">In bytes; null: no limit.</param>
record Status(
    string Container, string Dotnet, string Os, string Kernel, string Arch, int Cpus,
    long Memory, long? MemoryLimit, long Uptime, long Visits);

[JsonSerializable(typeof(Status))]
[JsonSourceGenerationOptions(PropertyNamingPolicy = JsonKnownNamingPolicy.CamelCase)]
partial class Json : JsonSerializerContext;
