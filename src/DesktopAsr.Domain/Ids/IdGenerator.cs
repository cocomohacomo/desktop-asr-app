using System.Security.Cryptography;

namespace DesktopAsr.Domain.Ids;

/// <summary>ID文字列の供給源。テストでは決定的な実装に差し替える。</summary>
public interface IIdSource
{
    /// <summary>
    /// 新しいIDを返す。<paramref name="isTaken"/> が true を返したIDは使わず再生成する（基本仕様6.2）。
    /// </summary>
    string NewId(Func<string, bool> isTaken);
}

/// <summary>暗号論的乱数による16文字IDの生成器。</summary>
public sealed class RandomIdSource : IIdSource
{
    /// <summary>36^16 の空間で衝突が続くことは事実上ないため、これを超えたら異常として扱う。</summary>
    private const int MaxAttempts = 64;

    public static RandomIdSource Shared { get; } = new();

    public string NewId(Func<string, bool> isTaken)
    {
        ArgumentNullException.ThrowIfNull(isTaken);
        for (var attempt = 0; attempt < MaxAttempts; attempt++)
        {
            var candidate = RandomNumberGenerator.GetString(EntityIdFormat.Alphabet, EntityIdFormat.Length);
            if (!isTaken(candidate))
            {
                return candidate;
            }
        }

        throw new InvalidOperationException("一意なIDを生成できませんでした。乱数源または重複判定を確認してください。");
    }
}
