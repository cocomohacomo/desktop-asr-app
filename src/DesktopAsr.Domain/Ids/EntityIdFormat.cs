namespace DesktopAsr.Domain.Ids;

/// <summary>
/// 基本仕様6.2: Chunk ID・Segment ID は固定桁16文字の英数字小文字（a-z, 0-9）。
/// 連番・内容ハッシュは使用しない。話者ID・Job IDも同じ形式を採用する（ADR-0002）。
/// </summary>
public static class EntityIdFormat
{
    public const int Length = 16;
    public const string Alphabet = "abcdefghijklmnopqrstuvwxyz0123456789";

    public static bool IsValid(string? value)
    {
        if (value is null || value.Length != Length)
        {
            return false;
        }

        foreach (var c in value)
        {
            if (c is not ((>= 'a' and <= 'z') or (>= '0' and <= '9')))
            {
                return false;
            }
        }

        return true;
    }

    internal static string Validate(string? value, string kind) =>
        IsValid(value)
            ? value!
            : throw new ArgumentException($"{kind} は16文字の英数字小文字である必要があります: '{value}'", nameof(value));
}

/// <summary>Chunk ID（音声区間の識別子）。</summary>
public readonly record struct ChunkId
{
    public ChunkId(string value) => Value = EntityIdFormat.Validate(value, nameof(ChunkId));

    public string Value { get; }

    public override string ToString() => Value;
}

/// <summary>Segment ID（本文・発話単位の識別子）。</summary>
public readonly record struct SegmentId
{
    public SegmentId(string value) => Value = EntityIdFormat.Validate(value, nameof(SegmentId));

    public string Value { get; }

    public override string ToString() => Value;
}

/// <summary>
/// アプリ側話者ID。ASRエンジンの識別特徴IDとは独立して管理する（基本仕様6.3）。
/// </summary>
public readonly record struct SpeakerId
{
    public SpeakerId(string value) => Value = EntityIdFormat.Validate(value, nameof(SpeakerId));

    public string Value { get; }

    public override string ToString() => Value;
}

/// <summary>非同期処理（ASR・再認識・バッチ等）のJob識別子。</summary>
public readonly record struct JobId
{
    public JobId(string value) => Value = EntityIdFormat.Validate(value, nameof(JobId));

    public string Value { get; }

    public override string ToString() => Value;
}

/// <summary>
/// Jobの世代。キャンセル・再開のたびに増加し、古い世代のイベントを破棄する判定に使う。
/// </summary>
public readonly record struct Generation(long Value) : IComparable<Generation>
{
    public static Generation Initial => new(0);

    public Generation Next() => new(checked(Value + 1));

    public int CompareTo(Generation other) => Value.CompareTo(other.Value);

    public static bool operator <(Generation left, Generation right) => left.Value < right.Value;

    public static bool operator >(Generation left, Generation right) => left.Value > right.Value;

    public static bool operator <=(Generation left, Generation right) => left.Value <= right.Value;

    public static bool operator >=(Generation left, Generation right) => left.Value >= right.Value;

    public override string ToString() => $"gen:{Value}";
}
