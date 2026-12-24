class Telemetry {
    void Record(Activity span, Player player) {
        // ruleid: privacy/csharp-contact-tag
        span.SetTag("contact", player.Email);
        // ruleid: privacy/csharp-contact-tag
        span.SetTag("contact", player.PhoneNumber);
        // ruleid: privacy/csharp-contact-tag
        span.AddTag("contact", player.Email);
        // ruleid: privacy/csharp-contact-tag
        span.AddTag("contact", player.PhoneNumber);
        // ruleid: privacy/csharp-contact-tag
        Activity.Current?.SetTag("contact", player.Email);
        // ruleid: privacy/csharp-contact-tag
        Activity.Current?.SetTag("contact", player.PhoneNumber);
        // ruleid: privacy/csharp-contact-tag
        Activity.Current?.AddTag("contact", player.Email);
        // ruleid: privacy/csharp-contact-tag
        Activity.Current?.AddTag("contact", player.PhoneNumber);
        // ok: privacy/csharp-contact-tag
        span.SetTag("verified", player.EmailVerified);
        // ok: privacy/csharp-contact-tag
        span.SetTag("contact", null);
        // ok: privacy/csharp-contact-tag
        SendConfirmation(player.Email);
    }
}
