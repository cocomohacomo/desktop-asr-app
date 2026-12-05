namespace DesktopAsr.Domain.Common;

/// <summary>ドメイン操作の失敗理由。Code は機械判定用、Message は利用者向け説明の素材。</summary>
public sealed record DomainError(string Code, string Message)
{
    public override string ToString() => $"{Code}: {Message}";
}

/// <summary>
/// 成功値または <see cref="DomainError"/> を持つ結果。
/// ドメイン操作は不正状態を確定させず、失敗を値として返す（例外は契約違反＝プログラミングエラーに限る）。
/// </summary>
public readonly struct Result<T>
{
    private readonly T? _value;
    private readonly DomainError? _error;

    private Result(T? value, DomainError? error)
    {
        _value = value;
        _error = error;
    }

    public bool IsSuccess => _error is null;

    public T Value => _error is null
        ? _value!
        : throw new InvalidOperationException($"失敗した結果の値は参照できません: {_error}");

    public DomainError Error => _error ?? throw new InvalidOperationException("成功した結果にエラーはありません。");

    public static Result<T> Ok(T value) => new(value, null);

    public static Result<T> Fail(DomainError error)
    {
        ArgumentNullException.ThrowIfNull(error);
        return new(default, error);
    }

    public static Result<T> Fail(string code, string message) => Fail(new DomainError(code, message));

    public Result<TOut> Then<TOut>(Func<T, Result<TOut>> next)
    {
        ArgumentNullException.ThrowIfNull(next);
        return IsSuccess ? next(_value!) : Result<TOut>.Fail(_error!);
    }

    public override string ToString() => IsSuccess ? $"Ok({_value})" : $"Fail({_error})";
}
