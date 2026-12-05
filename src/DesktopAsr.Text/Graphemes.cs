using System.Collections.Immutable;
using System.Globalization;

namespace DesktopAsr.Text;

/// <summary>
/// Unicode書記素クラスタ（拡張書記素クラスタ, UAX #29）単位の文字列操作。
/// 基本仕様16.25: カーソル移動・選択・削除・分割境界は書記素クラスタ境界に限定し、
/// 暗黙のUnicode正規化（NFC/NFD等）や文字置換を行わない。
/// </summary>
public static class Graphemes
{
    /// <summary>文字列を書記素クラスタ列へ分割する。コードポイント列は変更しない。</summary>
    public static ImmutableArray<string> Split(string text)
    {
        ArgumentNullException.ThrowIfNull(text);
        if (text.Length == 0)
        {
            return [];
        }

        var builder = ImmutableArray.CreateBuilder<string>();
        var index = 0;
        while (index < text.Length)
        {
            var length = StringInfo.GetNextTextElementLength(text, index);
            builder.Add(text.Substring(index, length));
            index += length;
        }

        return builder.ToImmutable();
    }

    /// <summary>書記素クラスタ数を返す。</summary>
    public static int Count(string text)
    {
        ArgumentNullException.ThrowIfNull(text);
        var count = 0;
        var index = 0;
        while (index < text.Length)
        {
            index += StringInfo.GetNextTextElementLength(text, index);
            count++;
        }

        return count;
    }

    /// <summary>UTF-16インデックスが書記素クラスタ境界（先頭・末尾を含む）かどうか。</summary>
    public static bool IsBoundary(string text, int utf16Index)
    {
        ArgumentNullException.ThrowIfNull(text);
        ArgumentOutOfRangeException.ThrowIfNegative(utf16Index);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(utf16Index, text.Length);

        var index = 0;
        while (index < utf16Index)
        {
            index += StringInfo.GetNextTextElementLength(text, index);
        }

        return index == utf16Index;
    }

    /// <summary>
    /// クラスタ列を連結して再分割したとき、同じクラスタ列に戻るかどうか。
    /// 挿入・削除によって隣接クラスタが結合（例: 基底文字の直後に結合文字が来る）すると false になる。
    /// </summary>
    public static bool IsStableSequence(IReadOnlyList<string> clusters)
    {
        ArgumentNullException.ThrowIfNull(clusters);
        var resplit = Split(string.Concat(clusters));
        if (resplit.Length != clusters.Count)
        {
            return false;
        }

        for (var i = 0; i < resplit.Length; i++)
        {
            if (!string.Equals(resplit[i], clusters[i], StringComparison.Ordinal))
            {
                return false;
            }
        }

        return true;
    }

    /// <summary>
    /// 貼り付け用に改行コードを除去する（基本仕様16.21.1: 複数行テキストは改行を除去して単一行として挿入）。
    /// CR, LF, CRLF, NEL(U+0085), LINE SEPARATOR(U+2028), PARAGRAPH SEPARATOR(U+2029) を対象とする。
    /// それ以外の文字は変更しない。
    /// </summary>
    public static string StripLineBreaks(string text)
    {
        ArgumentNullException.ThrowIfNull(text);
        if (text.AsSpan().IndexOfAny(LineBreaks) < 0)
        {
            return text;
        }

        return string.Create(text.Length - CountLineBreaks(text), text, static (span, source) =>
        {
            var written = 0;
            foreach (var c in source)
            {
                if (!IsLineBreak(c))
                {
                    span[written++] = c;
                }
            }
        });
    }

    private const string LineBreaks = "\r\n\u0085\u2028\u2029";

    private static bool IsLineBreak(char c) => LineBreaks.Contains(c, StringComparison.Ordinal);

    private static int CountLineBreaks(string text)
    {
        var count = 0;
        foreach (var c in text)
        {
            if (IsLineBreak(c))
            {
                count++;
            }
        }

        return count;
    }
}
