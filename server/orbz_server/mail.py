"""Outgoing mail for "forgot password" (plain smtplib; STARTTLS by default)."""
import logging
import smtplib
import ssl
from email.message import EmailMessage

log = logging.getLogger("orbz_server.mail")


class SmtpMailer:
    def __init__(self, cfg):
        self.cfg = cfg

    @property
    def configured(self):
        return bool(self.cfg.smtp_host and self.cfg.mail_from)

    def send(self, to, subject, body):
        if not self.configured:
            log.error("password mail not sent: smtp_host / mail_from are not configured")
            return False
        msg = EmailMessage()
        msg["From"], msg["To"], msg["Subject"] = self.cfg.mail_from, to, subject
        msg.set_content(body)
        try:
            with smtplib.SMTP(self.cfg.smtp_host, self.cfg.smtp_port, timeout=10) as s:
                if self.cfg.smtp_starttls:
                    s.starttls(context=ssl.create_default_context())    # verifies the mail server's certificate
                if self.cfg.smtp_user:
                    s.login(self.cfg.smtp_user, self.cfg.smtp_password)
                s.send_message(msg)
            return True
        except (OSError, smtplib.SMTPException) as exc:
            log.error("password mail to %s failed: %s", to.split("@")[-1], exc)
            return False
