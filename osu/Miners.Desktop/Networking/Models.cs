#nullable enable

using System.Collections.Generic;

namespace Miners.Desktop.Networking;

public enum GameMode
{
    Shared = 0,
    Race = 1,
}

public enum GamePhase
{
    Lobby = 0,
    Playing = 1,
    Finished = 2,
}

public enum CellState
{
    Hidden = 0,
    Revealed = 1,
    Flagged = 2,
}

public enum RaceStatus
{
    Racing = 0,
    Completed = 1,
    Exploded = 2,
}

public sealed class GameConfig
{
    public ushort Width { get; set; } = 20;
    public ushort Height { get; set; } = 16;
    public uint Mines { get; set; } = 50;
    public ulong Seed { get; set; } = 0x4d494e455253;
    public GameMode Mode { get; set; }
    public bool NoGuess { get; set; }
}

public sealed class CellView
{
    public uint Index { get; set; }
    public CellState State { get; set; }
    public byte Adjacent { get; set; }
    public bool Mine { get; set; }
    public ulong? Player { get; set; }
}

public sealed class Player
{
    public ulong Id { get; set; }
    public string Name { get; set; } = string.Empty;
    public ushort Team { get; set; }
    public bool Connected { get; set; }
}

public sealed class TeamStats
{
    public uint SafeRevealed { get; set; }
    public uint MinesHit { get; set; }
    public uint CorrectFlags { get; set; }
    public uint WrongFlags { get; set; }
}

public sealed class Team
{
    public ushort Id { get; set; }
    public string Name { get; set; } = string.Empty;
    public int Score { get; set; }
    public TeamStats Stats { get; set; } = new();
}

public sealed class TeamScore
{
    public ushort Id { get; set; }
    public int Score { get; set; }
    public TeamStats Stats { get; set; } = new();
}

public sealed class RaceTeam
{
    public ushort Id { get; set; }
    public RaceStatus Status { get; set; }
    public uint RemainingSafe { get; set; }
}

public sealed class RoomSnapshot
{
    public string Room { get; set; } = string.Empty;
    public ulong Revision { get; set; }
    public GamePhase Phase { get; set; }
    public GameConfig Config { get; set; } = new();
    public List<Player> Players { get; set; } = new();
    public List<Team> Teams { get; set; } = new();
    public List<CellView> Cells { get; set; } = new();
    public uint RemainingSafe { get; set; }
    public List<ushort> Winners { get; set; } = new();
    public List<RaceTeam> RaceTeams { get; set; } = new();
    public List<ushort> Ranking { get; set; } = new();
}

internal sealed class MatchUpdate
{
    public ulong Revision { get; set; }
    public List<CellView> Cells { get; set; } = new();
    public uint RemainingSafe { get; set; }
    public List<TeamScore> Teams { get; set; } = new();
    public GamePhase Phase { get; set; }
    public List<ushort> Winners { get; set; } = new();
    public ushort? BoardTeam { get; set; }
    public List<RaceTeam> RaceTeams { get; set; } = new();
    public List<ushort> Ranking { get; set; } = new();
}
