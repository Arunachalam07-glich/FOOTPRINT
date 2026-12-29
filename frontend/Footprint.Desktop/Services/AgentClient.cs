using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Footprint.Desktop.Models;

namespace Footprint.Desktop.Services;

public enum ConnectionState
{
    Connecting,
    Connected,
    Reconnecting,
    Unavailable,
}

public sealed class AgentException : Exception
{
    public string Code { get; }

    public AgentException(string code, string message)
        : base(message)
    {
        Code = code;
    }
}

/// <summary>Finds and starts the Rust monitoring agent when it is not running.</summary>
public static class AgentLauncher
{
    public static string? FindAgent()
    {
        var env = Environment.GetEnvironmentVariable("FOOTPRINT_AGENT_PATH");
        if (!string.IsNullOrWhiteSpace(env) && File.Exists(env))
        {
            return env;
        }

        var candidates = new List<string>();
        var baseDir = AppContext.BaseDirectory;
        candidates.Add(Path.Combine(baseDir, "footprint-agent.exe"));
        var dir = new DirectoryInfo(baseDir);
        for (var i = 0; i < 7 && dir is not null; i++, dir = dir.Parent)
        {
            candidates.Add(Path.Combine(dir.FullName, "target", "release", "footprint-agent.exe"));
            candidates.Add(Path.Combine(dir.FullName, "target", "debug", "footprint-agent.exe"));
        }
        return candidates.FirstOrDefault(File.Exists);
    }

    public static bool Launch(bool backgroundMonitoring, out string? error)
    {
        error = null;
        var exe = FindAgent();
        if (exe is null)
        {
            error = "The monitoring agent was not found. Build it with: cargo build --release -p footprint-agent";
            return false;
        }
        try
        {
            var psi = new ProcessStartInfo
            {
                FileName = exe,
                Arguments = backgroundMonitoring ? "" : "--stop-on-disconnect",
                UseShellExecute = false,
                CreateNoWindow = true,
                WindowStyle = ProcessWindowStyle.Hidden,
                WorkingDirectory = Path.GetDirectoryName(exe) ?? baseDir(),
            };
            Process.Start(psi);
            return true;
        }
        catch (Exception ex)
        {
            error = "The monitoring agent could not be started. " + ex.Message;
            return false;
        }

        static string baseDir() => AppContext.BaseDirectory;
    }
}

/// <summary>
/// Named-pipe client for the FOOTPRINT agent.
/// One shared connection serves every page; it reconnects automatically and
/// raises <see cref="StateReceived"/> for pushed monitoring updates.
/// </summary>
public sealed class AgentClient : IAsyncDisposable
{
    public const string PipeName = "footprint-agent-v1";

    private static readonly JsonSerializerOptions JsonOpts = new()
    {
        PropertyNameCaseInsensitive = true,
    };

    private readonly SemaphoreSlim _gate = new(1, 1);
    private readonly SemaphoreSlim _sendLock = new(1, 1);
    private readonly ConcurrentDictionary<long, TaskCompletionSource<JsonElement>> _pending = new();
    private NamedPipeClientStream? _pipe;
    private StreamReader? _reader;
    private StreamWriter? _writer;
    private CancellationTokenSource? _cts;
    private Task? _readLoop;
    private Task? _reconnectTask;
    private long _nextId;
    private volatile bool _disposed;

    public ConnectionState State { get; private set; } = ConnectionState.Connecting;
    public string StateDetail { get; private set; } = "";
    public bool BackgroundMonitoring { get; set; }
    public string AgentVersion { get; private set; } = "";
    public string AgentComputerName { get; private set; } = "";

    public event Action<OverviewState>? StateReceived;
    public event Action<ConnectionState, string>? ConnectionChanged;

    private void SetState(ConnectionState state, string detail)
    {
        State = state;
        StateDetail = detail;
        ConnectionChanged?.Invoke(state, detail);
    }

    public async Task StartAsync()
    {
        _cts = new CancellationTokenSource();
        await ConnectAsync(launchAgent: true, _cts.Token);
    }

    private static bool PipeExists()
    {
        try
        {
            using var probe = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut);
            probe.Connect(120);
            return true;
        }
        catch
        {
            return false;
        }
    }

    private async Task ConnectAsync(bool launchAgent, CancellationToken ct)
    {
        await _gate.WaitAsync(ct);
        try
        {
            if (_pipe is not null && State == ConnectionState.Connected)
            {
                return;
            }
            SetState(ConnectionState.Connecting, "Connecting to the monitoring agent...");

            if (launchAgent && !PipeExists())
            {
                if (!AgentLauncher.Launch(BackgroundMonitoring, out var launchError) && launchError is not null)
                {
                    SetState(ConnectionState.Unavailable, launchError);
                    return;
                }
            }

            NamedPipeClientStream? pipe = null;
            var deadline = DateTime.UtcNow + TimeSpan.FromSeconds(12);
            while (pipe is null && DateTime.UtcNow < deadline && !ct.IsCancellationRequested)
            {
                var candidate = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut, PipeOptions.Asynchronous);
                try
                {
                    await candidate.ConnectAsync(800, ct);
                    pipe = candidate;
                }
                catch (OperationCanceledException)
                {
                    candidate.Dispose();
                    return;
                }
                catch
                {
                    candidate.Dispose();
                    await Task.Delay(200, ct);
                }
            }

            if (pipe is null)
            {
                SetState(
                    ConnectionState.Unavailable,
                    "The FOOTPRINT monitoring agent is not responding. Make sure footprint-agent.exe can start.");
                return;
            }

            Attach(pipe);
            try
            {
                var hello = await RequestAsync<HelloState>("hello", null, TimeSpan.FromSeconds(5), ct);
                AgentVersion = hello.AgentVersion;
                AgentComputerName = hello.ComputerName;
                await RequestAsync<JsonElement>("subscribe", null, TimeSpan.FromSeconds(5), ct);
                SetState(ConnectionState.Connected, "Monitoring agent connected");
                _ = FetchOverviewAsync(ct);
            }
            catch (Exception)
            {
                Detach(pipe);
                SetState(ConnectionState.Reconnecting, "Reconnecting to the monitoring agent...");
                StartReconnectLoop();
            }
        }
        catch (OperationCanceledException)
        {
            // Shutdown in progress.
        }
        finally
        {
            _gate.Release();
        }
    }

    private async Task FetchOverviewAsync(CancellationToken ct)
    {
        try
        {
            var state = await RequestAsync<OverviewState>("get_overview", null, TimeSpan.FromSeconds(5), ct);
            StateReceived?.Invoke(state);
        }
        catch
        {
            // The subscription will deliver the next pushed state.
        }
    }

    private void Attach(NamedPipeClientStream pipe)
    {
        _pipe = pipe;
        _reader = new StreamReader(pipe, new UTF8Encoding(false), detectEncodingFromByteOrderMarks: false, bufferSize: 8192, leaveOpen: true);
        _writer = new StreamWriter(pipe, new UTF8Encoding(false), bufferSize: 8192, leaveOpen: true)
        {
            AutoFlush = false,
            NewLine = "\n",
        };
        var reader = _reader;
        _readLoop = Task.Run(() => ReadLoopAsync(pipe, reader));
    }

    private void Detach(NamedPipeClientStream? pipe)
    {
        if (pipe is not null && !ReferenceEquals(pipe, _pipe))
        {
            return;
        }
        _pipe = null;
        _writer = null;
        _reader = null;
        try
        {
            pipe?.Dispose();
        }
        catch
        {
            // Already closed.
        }
        foreach (var key in _pending.Keys)
        {
            if (_pending.TryRemove(key, out var tcs))
            {
                tcs.TrySetException(new AgentException("disconnected", "Connection to the monitoring agent was lost."));
            }
        }
    }

    private async Task ReadLoopAsync(NamedPipeClientStream pipe, StreamReader reader)
    {
        var token = _cts?.Token ?? CancellationToken.None;
        try
        {
            while (!token.IsCancellationRequested)
            {
                var line = await reader.ReadLineAsync(token);
                if (line is null)
                {
                    break;
                }
                if (line.Length == 0)
                {
                    continue;
                }
                using var doc = JsonDocument.Parse(line);
                var root = doc.RootElement;
                if (root.TryGetProperty("event", out var evName))
                {
                    if (evName.GetString() == "state" && root.TryGetProperty("data", out var data))
                    {
                        try
                        {
                            var state = data.Deserialize<OverviewState>(JsonOpts);
                            if (state is not null)
                            {
                                StateReceived?.Invoke(state);
                            }
                        }
                        catch
                        {
                            // Ignore a malformed push and keep the connection.
                        }
                    }
                }
                else if (root.TryGetProperty("id", out var idEl) && idEl.TryGetInt64(out var id))
                {
                    if (_pending.TryRemove(id, out var tcs))
                    {
                        tcs.TrySetResult(root.Clone());
                    }
                }
            }
        }
        catch (OperationCanceledException)
        {
            // Normal shutdown.
        }
        catch
        {
            // Pipe closed or malformed data; handled below.
        }

        if (_disposed || token.IsCancellationRequested || !ReferenceEquals(pipe, _pipe))
        {
            return;
        }
        Detach(pipe);
        SetState(ConnectionState.Reconnecting, "Connection to the monitoring agent was lost. Reconnecting...");
        StartReconnectLoop();
    }

    private void StartReconnectLoop()
    {
        if (_disposed || _reconnectTask is { IsCompleted: false })
        {
            return;
        }
        var token = _cts?.Token ?? CancellationToken.None;
        _reconnectTask = Task.Run(async () =>
        {
            while (!_disposed && !token.IsCancellationRequested && State != ConnectionState.Connected)
            {
                try
                {
                    await Task.Delay(1500, token);
                    await ConnectAsync(launchAgent: true, token);
                }
                catch (OperationCanceledException)
                {
                    break;
                }
                catch
                {
                    // Retry on the next tick.
                }
            }
        });
    }

    private readonly record struct AgentError(string Code, string Message);

    public async Task<T> RequestAsync<T>(string cmd, object? parameters, TimeSpan timeout, CancellationToken ct = default)
    {
        var writer = _writer;
        if (_pipe is null || writer is null)
        {
            throw new AgentException("not_connected", "Not connected to the monitoring agent.");
        }
        var id = Interlocked.Increment(ref _nextId);
        var tcs = new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);
        _pending[id] = tcs;
        var payload = new JsonObject
        {
            ["v"] = 1,
            ["id"] = id,
            ["cmd"] = cmd,
            ["params"] = parameters is null ? new JsonObject() : JsonSerializer.SerializeToNode(parameters),
        };
        var line = payload.ToJsonString();
        try
        {
            await _sendLock.WaitAsync(ct);
            try
            {
                var activeWriter = _writer;
                if (activeWriter is null || _pipe is null)
                {
                    throw new AgentException("not_connected", "Not connected to the monitoring agent.");
                }
                await activeWriter.WriteLineAsync(line.AsMemory(), ct);
                await activeWriter.FlushAsync(ct);
            }
            finally
            {
                _sendLock.Release();
            }

            using var cts = CancellationTokenSource.CreateLinkedTokenSource(ct);
            cts.CancelAfter(timeout);
            JsonElement root;
            try
            {
                root = await tcs.Task.WaitAsync(cts.Token);
            }
            catch (OperationCanceledException) when (!ct.IsCancellationRequested)
            {
                throw new AgentException("timeout", "The monitoring agent did not respond in time.");
            }

            var ok = root.TryGetProperty("ok", out var okEl) && okEl.ValueKind == JsonValueKind.True;
            if (!ok)
            {
                var code = "agent_error";
                var message = "The monitoring agent could not complete this request.";
                if (root.TryGetProperty("error", out var err) && err.ValueKind == JsonValueKind.Object)
                {
                    if (err.TryGetProperty("code", out var c) && c.GetString() is { Length: > 0 } cs)
                    {
                        code = cs;
                    }
                    if (err.TryGetProperty("message", out var m) && m.GetString() is { Length: > 0 } ms)
                    {
                        message = ms;
                    }
                }
                throw new AgentException(code, message);
            }

            if (!root.TryGetProperty("result", out var resultEl))
            {
                throw new AgentException("empty_result", "The monitoring agent returned an empty result.");
            }
            if (typeof(T) == typeof(JsonElement))
            {
                return (T)(object)resultEl.Clone();
            }
            var result = resultEl.Deserialize<T>(JsonOpts);
            if (result is null)
            {
                throw new AgentException("empty_result", "The monitoring agent returned an empty result.");
            }
            return result;
        }
        finally
        {
            _pending.TryRemove(id, out _);
        }
    }

    public Task<ScanNowResult> ScanNowAsync(CancellationToken ct = default) =>
        RequestAsync<ScanNowResult>("scan_now", null, TimeSpan.FromSeconds(95), ct);

    public async Task SetMonitoringAsync(bool enabled, CancellationToken ct = default)
    {
        await RequestAsync<JsonElement>("set_monitoring", new { enabled }, TimeSpan.FromSeconds(8), ct);
    }

    public async ValueTask DisposeAsync()
    {
        _disposed = true;
        try
        {
            _cts?.Cancel();
        }
        catch
        {
            // Ignore.
        }
        var pipe = _pipe;
        Detach(pipe);
        try
        {
            if (_readLoop is not null)
            {
                await Task.WhenAny(_readLoop, Task.Delay(600));
            }
            if (_reconnectTask is not null)
            {
                await Task.WhenAny(_reconnectTask, Task.Delay(600));
            }
        }
        catch
        {
            // Ignore shutdown races.
        }
        _cts?.Dispose();
    }
}
